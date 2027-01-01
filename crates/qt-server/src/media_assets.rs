//! Private, bounded storage for authenticated Qt media uploads.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use http_body_util::BodyExt as _;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode, header};
use rand::{Rng as _, distr::Alphanumeric};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{Mutex, Semaphore};

use crate::http::{self, Body};

const MAX_FILES: usize = 256;
const LIFETIME: Duration = Duration::from_secs(24 * 3600);

pub struct MediaAsset {
    pub(crate) path: PathBuf,
    pub(crate) mime: String,
}

pub struct MediaAssets {
    root: PathBuf,
    limit: usize,
    uploads: Semaphore,
    commit: Mutex<()>,
}

struct TemporaryUpload(PathBuf);

impl Drop for TemporaryUpload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) async fn private_directory(path: &Path) -> std::io::Result<()> {
    tokio::fs::create_dir_all(path).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).await?;
    }
    Ok(())
}

pub(crate) async fn private_file(path: &Path) -> std::io::Result<tokio::fs::File> {
    let mut options = tokio::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path).await
}

impl MediaAssets {
    pub fn new(root: PathBuf, limit: usize) -> Self {
        Self {
            root,
            limit,
            uploads: Semaphore::new(4),
            commit: Mutex::new(()),
        }
    }

    pub async fn upload(&self, request: Request<Incoming>) -> Response<Body> {
        let mime = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        let Some(ext) = extension(&mime) else {
            return http::error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported media type");
        };
        let Ok(_slot) = self.uploads.try_acquire() else {
            return http::error(StatusCode::TOO_MANY_REQUESTS, "Too many concurrent uploads");
        };
        if private_directory(&self.root).await.is_err() {
            return http::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Upload storage is unavailable",
            );
        }

        let id: String = rand::rng()
            .sample_iter(Alphanumeric)
            .take(32)
            .map(char::from)
            .collect();
        let path = self.root.join(format!(".{id}.tmp"));
        let Ok(opened) = private_file(&path).await else {
            return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot start upload");
        };
        let temp = TemporaryUpload(path);
        let mut file = opened;
        let mut size = 0usize;
        let mut body = request.into_body();
        while let Some(frame) = body.frame().await {
            let Ok(frame) = frame else {
                return http::error(StatusCode::BAD_REQUEST, "Cannot read upload");
            };
            let Ok(data) = frame.into_data() else {
                continue;
            };
            size = size.saturating_add(data.len());
            if size > self.limit {
                return http::error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!("Upload exceeds {} bytes", self.limit),
                );
            }
            if file.write_all(&data).await.is_err() {
                return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot write upload");
            }
        }
        if size == 0 {
            return http::error(StatusCode::BAD_REQUEST, "Upload is empty");
        }
        if file.sync_all().await.is_err() {
            return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot save upload");
        }
        drop(file);

        let _commit = self.commit.lock().await;
        if self.remove_expired().await >= MAX_FILES {
            return http::error(
                StatusCode::INSUFFICIENT_STORAGE,
                "Media upload storage is full",
            );
        }
        let path = self.root.join(format!("{id}.{ext}"));
        let meta = self.root.join(format!("{id}.meta"));
        if tokio::fs::rename(&temp.0, &path).await.is_err() {
            return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot save upload");
        }
        let save_meta = async {
            let mut file = private_file(&meta).await?;
            file.write_all(mime.as_bytes()).await
        };
        if save_meta.await.is_err() {
            let _ = tokio::fs::remove_file(&meta).await;
            let _ = tokio::fs::remove_file(&path).await;
            return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot register upload");
        }
        http::json(
            StatusCode::CREATED,
            &serde_json::json!({"id": id, "mime": mime, "size": size, "expires_in": LIFETIME.as_secs()}),
        )
    }

    pub async fn resolve(&self, id: &str) -> Result<MediaAsset, (StatusCode, String)> {
        if !valid_id(id) {
            return Err((StatusCode::BAD_REQUEST, "Invalid media id".into()));
        }
        let missing = || {
            (
                StatusCode::NOT_FOUND,
                "Media asset not found or expired".into(),
            )
        };
        let meta = self.root.join(format!("{id}.meta"));
        let stat = tokio::fs::metadata(&meta).await.map_err(|_| missing())?;
        if aged(stat.modified()) {
            return Err(missing());
        }
        let mime = tokio::fs::read_to_string(meta)
            .await
            .map_err(|_| missing())?;
        let ext = extension(&mime).ok_or_else(missing)?;
        let path = tokio::fs::canonicalize(self.root.join(format!("{id}.{ext}")))
            .await
            .map_err(|_| missing())?;
        Ok(MediaAsset { path, mime })
    }

    pub async fn delete(&self, id: &str) -> Response<Body> {
        let _commit = self.commit.lock().await;
        match self.resolve(id).await {
            Ok(asset) => {
                if tokio::fs::remove_file(&asset.path).await.is_err() {
                    return http::error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot delete upload");
                }
                let _ = tokio::fs::remove_file(self.root.join(format!("{id}.meta"))).await;
                let mut response = Response::new(http::full(""));
                *response.status_mut() = StatusCode::NO_CONTENT;
                response
            }
            Err((status, message)) => http::error(status, message),
        }
    }

    async fn remove_expired(&self) -> usize {
        let Ok(mut entries) = tokio::fs::read_dir(&self.root).await else {
            return MAX_FILES;
        };
        let mut count = 0;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = name.strip_suffix(".meta").filter(|id| valid_id(id)) else {
                continue;
            };
            if let Ok(stat) = entry.metadata().await
                && aged(stat.modified())
            {
                let meta = entry.path();
                if let Ok(mime) = tokio::fs::read_to_string(&meta).await
                    && let Some(ext) = extension(&mime)
                {
                    let _ = tokio::fs::remove_file(self.root.join(format!("{id}.{ext}"))).await;
                }
                let _ = tokio::fs::remove_file(meta).await;
            } else {
                count += 1;
            }
        }
        count
    }
}

fn aged(modified: std::io::Result<SystemTime>) -> bool {
    modified
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age >= LIFETIME)
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn extension(mime: &str) -> Option<&'static str> {
    Some(match mime {
        qt_core::workflow::providers::supra::BUNDLE_MIME
        | qt_core::workflow::providers::turnaround::BUNDLE_MIME => "zip",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" => "mp3",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        "audio/mp4" => "m4a",
        "audio/ogg" => "ogg",
        _ => return None,
    })
}
