//! Authenticated client for Qt's local model gateway.

use std::{path::Path, time::Duration};

use reqwest::{Client, Method, Response, Url, header};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_util::io::ReaderStream;

use crate::{Settings, ollama::InstanceKind};

const UPLOAD_LIMIT: u64 = 128 * 1024 * 1024;
const RESULT_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone)]
pub struct ModelGateway {
    pub endpoint: String,
    pub api_key: String,
}

impl ModelGateway {
    pub fn from_env() -> Self {
        Self::from_default_sources(None)
    }

    /// Use the installation's Plex connection when there is no explicit
    /// environment override. Pass global settings so project data cannot
    /// redirect a credential.
    pub fn plex_defaults(global_settings: &Settings) -> Self {
        Self::from_default_sources(Some(global_settings))
    }

    fn from_default_sources(settings: Option<&Settings>) -> Self {
        Self::defaults(
            settings,
            std::env::var("QT_MODEL_GATEWAY_URL").ok(),
            std::env::var("QT_SERVER_API_KEY").ok(),
        )
    }

    fn defaults(
        settings: Option<&Settings>,
        endpoint: Option<String>,
        api_key: Option<String>,
    ) -> Self {
        if endpoint.is_none()
            && api_key.is_none()
            && let Some(instance) = settings.and_then(|s| {
                s.ollama_instances().into_iter().find(|instance| {
                    instance.id == "plex" && instance.kind == InstanceKind::OpenAiCompatible
                })
            })
        {
            return Self {
                endpoint: instance.base_url,
                api_key: instance.api_key.unwrap_or_default(),
            };
        }
        Self {
            endpoint: endpoint.unwrap_or_else(|| "http://plex.local:4000".into()),
            api_key: api_key.unwrap_or_default(),
        }
    }

    fn request(&self, method: Method, path: &str) -> Result<reqwest::RequestBuilder, String> {
        let mut url = Url::parse(self.endpoint.trim()).map_err(|_| "Enter a valid gateway URL.")?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Enter an HTTP or HTTPS gateway URL.".into());
        }
        if self.api_key.contains(['\r', '\n']) {
            return Err("The API key is invalid.".into());
        }
        let prefix = url.path().trim_end_matches('/');
        url.set_path(&format!("{prefix}{path}"));
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Could not create the gateway client.")?;
        let request = client.request(method, url);
        let key = self.api_key.trim();
        Ok(if key.is_empty() {
            request
        } else {
            request.bearer_auth(key)
        })
    }

    pub async fn models(&self) -> Result<Value, String> {
        get_json(self.request(Method::GET, "/v1/models")?).await
    }

    pub async fn upload(&self, path: &Path) -> Result<String, String> {
        let mime = mime(path).ok_or("Unsupported attachment file type.")?;
        self.upload_media(path, mime).await
    }

    pub async fn upload_media(&self, path: &Path, mime: &str) -> Result<String, String> {
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|_| format!("Could not open {}.", path.display()))?;
        let metadata = file
            .metadata()
            .await
            .map_err(|_| "Could not inspect attachment.")?;
        let size = metadata.len();
        if !metadata.is_file() || size == 0 || size > UPLOAD_LIMIT {
            return Err("An attachment must be a file between 1 byte and 128 MiB.".into());
        }
        let stream = ReaderStream::new(file.take(size));
        read_id(
            get_json(
                self.request(Method::POST, "/v1/assets")?
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::CONTENT_LENGTH, size)
                    .body(reqwest::Body::wrap_stream(stream)),
            )
            .await?,
        )
    }

    pub async fn delete_asset(&self, id: &str) {
        if let Ok(path) = resource("assets", id)
            && let Ok(request) = self.request(Method::DELETE, &path)
        {
            let _ = request.send().await;
        }
    }

    pub async fn submit(&self, path: &str, request: Value) -> Result<String, String> {
        read_id(
            get_json(
                self.request(Method::POST, "/v1/jobs")?
                    .json(&json!({"path": path, "request": request})),
            )
            .await?,
        )
    }

    pub async fn status(&self, id: &str) -> Result<Value, String> {
        get_json(self.request(Method::GET, &resource("jobs", id)?)?).await
    }

    pub async fn cancel(&self, id: &str) -> Result<(), String> {
        checked(self.request(Method::DELETE, &resource("jobs", id)?)?)
            .await
            .map(drop)
    }

    pub async fn download(&self, id: &str, destination: &Path) -> Result<(), String> {
        self.download_checked(id, destination, None).await
    }

    pub async fn download_wav(&self, id: &str, destination: &Path) -> Result<(), String> {
        self.download_checked(id, destination, Some("audio/wav"))
            .await
    }

    pub(crate) async fn download_checked(
        &self,
        id: &str,
        destination: &Path,
        mime: Option<&str>,
    ) -> Result<(), String> {
        let path = format!("{}/result", resource("jobs", id)?);
        let mut response = checked(self.request(Method::GET, &path)?).await?;
        if let Some(expected) = mime {
            let advertised = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .map(str::trim);
            if !advertised.is_some_and(|value| value.eq_ignore_ascii_case(expected)) {
                return Err(format!("The gateway result must use {expected}."));
            }
        }
        let folder = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temporary = tempfile::Builder::new()
            .prefix(".qt-job-")
            .tempfile_in(folder)
            .map_err(|_| "Could not create a file in the selected folder.")?;
        let (file, temporary) = temporary.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut received = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "The download was interrupted.")?
        {
            received += chunk.len() as u64;
            if received > RESULT_LIMIT {
                return Err("The gateway result exceeds 512 MiB.".into());
            }
            file.write_all(&chunk)
                .await
                .map_err(|_| "Could not write the result.")?;
        }
        file.sync_all()
            .await
            .map_err(|_| "Could not save the result.")?;
        drop(file);
        let destination = destination.to_owned();
        tokio::task::spawn_blocking(move || {
            temporary.persist_noclobber(destination).map_err(|error| {
                if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                    "A file already exists at the selected destination."
                } else {
                    "Could not save the result in the selected folder."
                }
            })
        })
        .await
        .map_err(|_| "Could not finish the download.")??;
        Ok(())
    }
}

fn resource(collection: &str, id: &str) -> Result<String, String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err("The gateway ID is invalid.".into());
    }
    Ok(format!("/v1/{collection}/{id}"))
}

fn read_id(value: Value) -> Result<String, String> {
    let id = value["id"]
        .as_str()
        .ok_or("The gateway did not return an ID.")?;
    resource("jobs", id)?;
    Ok(id.to_owned())
}

async fn checked(request: reqwest::RequestBuilder) -> Result<Response, String> {
    let response = request
        .send()
        .await
        .map_err(|_| "Could not reach the model gateway.")?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        // A gateway can proxy worker errors. Leave its response body out of the
        // desktop notification because it may contain remote paths or prompts.
        return Err(format!("The gateway returned HTTP {status}."));
    }
    Ok(response)
}

async fn get_json(request: reqwest::RequestBuilder) -> Result<Value, String> {
    checked(request)
        .await?
        .json()
        .await
        .map_err(|_| "The gateway returned an invalid response.".into())
}

fn mime(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "m4a" => "audio/mp4",
            "ogg" => "audio/ogg",
            "flac" => "audio/flac",
            "mp4" => "video/mp4",
            "mov" => "video/quicktime",
            "webm" => "video/webm",
            _ => return None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ollama::OllamaInstance;

    #[test]
    fn plex_connection_does_not_mix_profile_credentials_with_overrides() {
        let mut settings = Settings::default();
        let mut plex = OllamaInstance::openai_compatible("plex", "https://plex.example");
        plex.api_key = Some("profile-test-key".into());
        settings.set_ollama_instances(&[plex.clone()]);
        let gateway = ModelGateway::defaults(Some(&settings), None, None);
        assert_eq!(gateway.endpoint, "https://plex.example");
        assert_eq!(gateway.api_key, "profile-test-key");

        let gateway =
            ModelGateway::defaults(Some(&settings), Some("https://other.example".into()), None);
        assert_eq!(gateway.endpoint, "https://other.example");
        assert!(gateway.api_key.is_empty());
        let gateway = ModelGateway::defaults(Some(&settings), None, Some("env-test-key".into()));
        assert_eq!(gateway.endpoint, "http://plex.local:4000");
        assert_eq!(gateway.api_key, "env-test-key");

        plex.enabled = false;
        settings.set_ollama_instances(&[plex]);
        let gateway = ModelGateway::defaults(Some(&settings), None, None);
        assert_eq!(gateway.endpoint, "http://plex.local:4000");
        assert!(gateway.api_key.is_empty());
    }
}
