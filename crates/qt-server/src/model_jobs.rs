//! Bounded, cancellable background model responses stored on disk.

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::FutureExt as _;
use hyper::{
    Response, StatusCode,
    body::{Bytes, Frame},
    header::CONTENT_TYPE,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::http::{self, Body};
use crate::media_assets::{private_directory, private_file};

const MAX_JOBS: usize = 128;
const MAX_RUNNING: usize = 4;
const MAX_RESULT_BYTES: u64 = 512 * 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(3600);
const JOB_TIMEOUT: Duration = Duration::from_secs(95 * 60);
const SOUND_EFFECTS_TIMEOUT: Duration = Duration::from_secs(270 * 60);

pub(crate) fn timeout_for_path(path: &str) -> Duration {
    if path == "/v1/audio/sound-effects" {
        SOUND_EFFECTS_TIMEOUT
    } else {
        JOB_TIMEOUT
    }
}
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct ModelJobs {
    root: PathBuf,
    jobs: Arc<Mutex<HashMap<String, Job>>>,
}

struct Job {
    state: &'static str,
    cancel: CancellationToken,
    content_type: Option<hyper::header::HeaderValue>,
    response_status: StatusCode,
    error: Option<String>,
    bytes: u64,
    stored: bool,
}

impl ModelJobs {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn jobs(&self) -> MutexGuard<'_, HashMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn enqueue(
        &self,
        timeout: Duration,
        future: impl Future<Output = Response<Body>> + Send + 'static,
    ) -> Response<Body> {
        let id = format!(
            "{:x}-{:x}-{:x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let cancel = CancellationToken::new();
        {
            let mut jobs = self.jobs();
            if jobs.len() >= MAX_JOBS {
                return http::error(StatusCode::SERVICE_UNAVAILABLE, "Model job storage is full");
            }
            jobs.insert(
                id.clone(),
                Job {
                    state: "queued",
                    cancel: cancel.clone(),
                    content_type: None,
                    response_status: StatusCode::OK,
                    error: None,
                    bytes: 0,
                    stored: false,
                },
            );
        }
        let this = self.clone();
        let task_id = id.clone();
        tokio::spawn(async move {
            // The slot is held for the entire upstream response and disk write.
            let permit = tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                p = slots().acquire_owned() => p.ok(),
            };
            let outcome = if let Some(_permit) = permit {
                if let Some(job) = this.jobs().get_mut(&task_id) {
                    job.state = "running";
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => Err("Cancelled".to_owned()),
                    result = tokio::time::timeout(timeout, std::panic::AssertUnwindSafe(this.store(&task_id, future)).catch_unwind()) =>
                        match result {
                            Ok(Ok(result)) => result,
                            Ok(Err(_)) => Err("Model job failed unexpectedly".to_owned()),
                            Err(_) => Err("Model job timed out".to_owned()),
                        },
                }
            } else {
                Err("Cancelled".to_owned())
            };
            {
                let mut jobs = this.jobs();
                if let Some(job) = jobs.get_mut(&task_id) {
                    if cancel.is_cancelled() {
                        job.state = "cancelled";
                    } else {
                        match outcome {
                            Ok((status, content_type, bytes)) => {
                                job.response_status = status;
                                job.content_type = content_type;
                                job.bytes = bytes;
                                job.stored = true;
                                job.state = if status.is_success() {
                                    "succeeded"
                                } else {
                                    "failed"
                                };
                                if !status.is_success() {
                                    job.error = Some(format!("Upstream returned {status}"));
                                }
                            }
                            Err(error) => {
                                job.state = "failed";
                                job.error = Some(error);
                            }
                        }
                    }
                }
            }
            let stored = this.jobs().get(&task_id).is_some_and(|job| job.stored);
            if !stored {
                let _ = tokio::fs::remove_file(this.path(&task_id)).await;
            }
            tokio::time::sleep(LIFETIME).await;
            this.jobs().remove(&task_id);
            let _ = tokio::fs::remove_file(this.path(&task_id)).await;
        });
        http::json(StatusCode::ACCEPTED, &json!({"id": id, "status": "queued"}))
    }

    fn path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.result"))
    }

    async fn store(
        &self,
        id: &str,
        future: impl Future<Output = Response<Body>>,
    ) -> Result<(StatusCode, Option<hyper::header::HeaderValue>, u64), String> {
        use http_body_util::BodyExt as _;
        let response = future.await;
        let status = response.status();
        let content_type = response.headers().get(CONTENT_TYPE).cloned();
        private_directory(&self.root)
            .await
            .map_err(|e| e.to_string())?;
        let mut file = private_file(&self.path(id))
            .await
            .map_err(|e| e.to_string())?;
        let mut body = response.into_body();
        let mut bytes = 0u64;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| e.to_string())?;
            if let Ok(data) = frame.into_data() {
                bytes = bytes.saturating_add(data.len() as u64);
                if bytes > MAX_RESULT_BYTES {
                    return Err("Model result exceeds size limit".into());
                }
                file.write_all(&data).await.map_err(|e| e.to_string())?;
            }
        }
        file.flush().await.map_err(|e| e.to_string())?;
        Ok((status, content_type, bytes))
    }

    pub async fn status(&self, id: &str) -> Response<Body> {
        let jobs = self.jobs();
        match jobs.get(id) {
            Some(job) => http::json(
                StatusCode::OK,
                &json!({"id": id, "status": job.state, "error": job.error, "bytes": job.bytes}),
            ),
            None => http::error(StatusCode::NOT_FOUND, "Model job not found"),
        }
    }

    pub async fn cancel(&self, id: &str) -> Response<Body> {
        let jobs = self.jobs();
        match jobs.get(id) {
            Some(job) if matches!(job.state, "queued" | "running") => {
                job.cancel.cancel();
                http::json(
                    StatusCode::ACCEPTED,
                    &json!({"id": id, "status": "cancelling"}),
                )
            }
            Some(job) => http::json(StatusCode::OK, &json!({"id": id, "status": job.state})),
            None => http::error(StatusCode::NOT_FOUND, "Model job not found"),
        }
    }

    pub async fn result(&self, id: &str) -> Response<Body> {
        let (status, content_type) = {
            let jobs = self.jobs();
            let Some(job) = jobs.get(id) else {
                return http::error(StatusCode::NOT_FOUND, "Model job not found");
            };
            if !job.stored {
                return http::error(
                    StatusCode::CONFLICT,
                    job.error
                        .clone()
                        .unwrap_or_else(|| format!("Model job is {}", job.state)),
                );
            }
            (job.response_status, job.content_type.clone())
        };
        let file = match tokio::fs::File::open(self.path(id)).await {
            Ok(file) => file,
            Err(_) => return http::error(StatusCode::NOT_FOUND, "Model result unavailable"),
        };
        let stream = futures::stream::try_unfold(file, |mut file| async move {
            let mut buf = vec![0; 64 * 1024];
            let n = file.read(&mut buf).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.truncate(n);
            Ok(Some((Frame::data(Bytes::from(buf)), file)))
        });
        let mut response = Response::new(http::stream(stream));
        *response.status_mut() = status;
        if let Some(content_type) = content_type {
            response.headers_mut().insert(CONTENT_TYPE, content_type);
        }
        response
    }
}

fn slots() -> Arc<tokio::sync::Semaphore> {
    static SLOTS: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    SLOTS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(MAX_RUNNING)))
        .clone()
}
