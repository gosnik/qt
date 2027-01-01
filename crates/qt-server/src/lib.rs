//! Headless qt web server (`qt-cli serve`, `qt --headless`).
//!
//! One HTTP listener replaces both of Plex's ai-stack services:
//!
//! - the local model gateway ([`gateway`]): `/v1/models` and the OpenAI
//!   (and Anthropic / Responses) compatible `/v1/*` API, routed to the
//!   `settings.localModels` workers (Strata, llama.cpp, image and speech
//!   servers) with exclusive GPU switching;
//! - the agent task API ([`agent`]): `/run`, `/stream`, `/sessions` and
//!   `/usage`, where each task is a qt agent turn with tools.
//!
//! `GET /health` is always open; everything else needs the API key when
//! one is configured.

pub mod agent;
pub mod cli;
pub mod config;
pub mod gateway;
pub mod http;
pub mod routing;

mod image_edit_media;
mod media_assets;
mod model_jobs;
mod model_media;

use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use hyper::body::{Bytes, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use qt_runtime::Runtime;
use serde_json::json;
use tokio::net::TcpListener;

pub use config::ServerConfig;

use crate::agent::{Agent, TaskRequest};
use crate::gateway::Gateway;
use crate::http::Body;
use crate::media_assets::MediaAssets;
use crate::model_jobs::ModelJobs;

/// Shared request state.
pub struct Server {
    config: ServerConfig,
    gateway: Option<Arc<Gateway>>,
    media_assets: Option<Arc<MediaAssets>>,
    model_jobs: Option<ModelJobs>,
    agent: Option<Arc<Agent>>,
}

impl Server {
    pub fn new(runtime: &Runtime, config: ServerConfig) -> Self {
        let media_root = runtime.agent_home().root().join("model-media");
        let media_assets = config.gateway.then(|| {
            Arc::new(MediaAssets::new(
                media_root.join("assets"),
                config.max_body_bytes,
            ))
        });
        let model_jobs = config
            .gateway
            .then(|| ModelJobs::new(media_root.join("jobs")));
        let gateway = media_assets.as_ref().map(|assets| {
            Arc::new(
                Gateway::new(
                    runtime.local_models().clone(),
                    config.upstream_url.clone(),
                    config.max_body_bytes,
                    config.api_key.is_some(),
                )
                .with_media_assets(assets.clone()),
            )
        });
        let agent = config
            .agent
            .enabled
            .then(|| Arc::new(Agent::new(runtime.clone(), config.agent.clone())));
        Self {
            config,
            gateway,
            media_assets,
            model_jobs,
            agent,
        }
    }

    pub fn agent(&self) -> Option<&Arc<Agent>> {
        self.agent.as_ref()
    }

    fn authorized(&self, request: &Request<Incoming>) -> bool {
        let Some(expected) = &self.config.api_key else {
            return true;
        };
        let headers = request.headers();
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            });
        let api_key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
        [bearer, api_key]
            .into_iter()
            .flatten()
            .any(|given| constant_time_eq(given.trim().as_bytes(), expected.as_bytes()))
    }

    fn health(&self) -> Response<Body> {
        let models = self.gateway.as_deref().map(Gateway::models);
        let backend = models.and_then(|m| m.active(qt_core::local_models::DEFAULT_GROUP));
        http::json(
            StatusCode::OK,
            &json!({
                "status": "ok",
                "backend": backend,
                "busy": models.is_some_and(|m| m.busy()),
                "workers": models.map(|m| m.status()).unwrap_or_default(),
                "agent": self.agent.is_some(),
                "version": env!("CARGO_PKG_VERSION"),
            }),
        )
    }

    /// Route one request.
    pub async fn handle(self: Arc<Self>, request: Request<Incoming>) -> Response<Body> {
        let method = request.method().clone();
        let path = request.uri().path().to_string();
        tracing::debug!(target: "qt_server", %method, %path, "request");
        if method == Method::OPTIONS {
            let mut response = Response::new(http::full(""));
            *response.status_mut() = StatusCode::NO_CONTENT;
            return response;
        }
        if matches!(path.as_str(), "/health" | "/api/health") && method == Method::GET {
            return self.health();
        }
        if !self.authorized(&request) {
            let mut response = http::error(StatusCode::UNAUTHORIZED, "Unauthorized");
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            return response;
        }
        let limit = self.config.max_body_bytes;
        if let Some(assets) = &self.media_assets {
            if method == Method::POST && path == "/v1/assets" {
                return assets.upload(request).await;
            }
            if method == Method::DELETE
                && let Some(id) = path.strip_prefix("/v1/assets/")
            {
                return assets.delete(id).await;
            }
        }
        if let (Some(gateway), Some(jobs)) = (&self.gateway, &self.model_jobs) {
            if method == Method::POST && path == "/v1/jobs" {
                return submit_model_job(jobs, gateway.clone(), request.into_body(), limit).await;
            }
            if let Some(id) = path.strip_prefix("/v1/jobs/") {
                if method == Method::GET {
                    return if let Some(id) = id.strip_suffix("/result") {
                        jobs.result(id).await
                    } else {
                        jobs.status(id).await
                    };
                }
                if method == Method::DELETE {
                    return jobs.cancel(id).await;
                }
            }
        }
        if let Some(agent) = &self.agent {
            match (&method, path.as_str()) {
                (&Method::POST, "/run") => {
                    return match task_request(request.into_body(), limit).await {
                        Ok(task) => agent.run(task).await,
                        Err((status, message)) => http::detail(status, message),
                    };
                }
                (&Method::POST, "/stream") => {
                    return match task_request(request.into_body(), limit).await {
                        Ok(task) => agent::stream(agent.clone(), task),
                        Err((status, message)) => http::detail(status, message),
                    };
                }
                (&Method::POST, "/sessions") => {
                    return match agent.create_session().await {
                        Ok(id) => http::json(StatusCode::OK, &json!({ "session_id": id })),
                        Err(e) => http::detail(StatusCode::INTERNAL_SERVER_ERROR, e),
                    };
                }
                (&Method::GET, "/sessions") => {
                    return http::json(StatusCode::OK, &agent.list_sessions().await);
                }
                (&Method::GET, p) if p.starts_with("/sessions/") => {
                    return match agent.describe_session(&p["/sessions/".len()..]).await {
                        Ok(value) => http::json(StatusCode::OK, &value),
                        Err((status, message)) => http::detail(status, message),
                    };
                }
                (&Method::GET, "/usage") => return http::json(StatusCode::OK, &agent.usage()),
                (&Method::DELETE, "/usage") => {
                    agent.reset_usage();
                    return http::json(StatusCode::OK, &json!({ "status": "reset" }));
                }
                _ => {}
            }
        }
        match &self.gateway {
            Some(gateway) => gateway.handle(request).await,
            None => http::detail(StatusCode::NOT_FOUND, "Not Found"),
        }
    }
}

#[derive(serde::Deserialize)]
struct ModelJobRequest {
    path: String,
    request: serde_json::Map<String, serde_json::Value>,
}

async fn submit_model_job(
    jobs: &ModelJobs,
    gateway: Arc<Gateway>,
    body: Incoming,
    limit: usize,
) -> Response<Body> {
    let bytes = match http::read_body(body, limit.min(1024 * 1024)).await {
        Ok(bytes) => bytes,
        Err((status, message)) => return http::error(status, message),
    };
    let job: ModelJobRequest = match serde_json::from_slice(&bytes) {
        Ok(job) => job,
        Err(error) => {
            return http::error(
                StatusCode::BAD_REQUEST,
                format!("Invalid model job: {error}"),
            );
        }
    };
    if !matches!(
        job.path.as_str(),
        "/v1/chat/completions"
            | "/v1/responses"
            | "/v1/images/generations"
            | "/v1/images/edits"
            | "/v1/audio/speech"
            | "/v1/audio/sound-effects"
            | "/v1/3d/generations"
            | qt_core::workflow::providers::supra::ROUTE
            | qt_core::workflow::providers::supra::PREPARE_ROUTE
            | qt_core::workflow::providers::turnaround::ROUTE
            | "/v1/videos/generations"
            | "/sdapi/v1/img2img"
            | "/sdapi/v1/txt2img"
    ) {
        return http::error(StatusCode::BAD_REQUEST, "Unsupported model job path");
    }
    let request = Request::post(job.path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Bytes::from(
            serde_json::Value::Object(job.request).to_string(),
        ));
    let Ok(request) = request else {
        return http::error(StatusCode::BAD_REQUEST, "Invalid model job request");
    };
    let (parts, body) = request.into_parts();
    jobs.enqueue(model_jobs::timeout_for_path(parts.uri.path()), async move {
        gateway.handle_buffered(parts, body, true).await
    })
    .await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn task_request(body: Incoming, limit: usize) -> Result<TaskRequest, (StatusCode, String)> {
    let bytes = http::read_body(body, limit).await?;
    serde_json::from_slice(&bytes).map_err(|e| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Invalid task request: {e}"),
        )
    })
}

/// Serve on `listener` until `shutdown` resolves.
pub async fn serve(
    server: Arc<Server>,
    listener: TcpListener,
    shutdown: impl Future<Output = ()>,
) -> Result<()> {
    tokio::pin!(shutdown);
    let cors = server.config.cors;
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    tracing::warn!(target: "qt_server", "accept failed: {e}");
                    continue;
                }
            },
            () = &mut shutdown => return Ok(()),
        };
        let server = server.clone();
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let server = server.clone();
                async move {
                    let mut response = server.handle(request).await;
                    if cors {
                        let headers = response.headers_mut();
                        headers.insert(
                            header::ACCESS_CONTROL_ALLOW_ORIGIN,
                            HeaderValue::from_static("*"),
                        );
                        headers.insert(
                            header::ACCESS_CONTROL_ALLOW_HEADERS,
                            HeaderValue::from_static("Content-Type, Authorization, X-Api-Key"),
                        );
                        headers.insert(
                            header::ACCESS_CONTROL_ALLOW_METHODS,
                            HeaderValue::from_static("GET, POST, OPTIONS, DELETE"),
                        );
                    }
                    Ok::<_, Infallible>(response)
                }
            });
            if let Err(e) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                tracing::debug!(target: "qt_server", %peer, "connection ended: {e}");
            }
        });
    }
}

/// Bind, serve until Ctrl-C / SIGTERM, then stop the local workers.
pub fn run(runtime: &Runtime, config: ServerConfig) -> Result<()> {
    config.check_exposure().map_err(anyhow::Error::msg)?;
    let address = format!("{}:{}", config.host, config.port);
    let server = Arc::new(Server::new(runtime, config));
    if let Some(agent) = server.agent() {
        for diagnostic in agent.diagnostics() {
            eprintln!("Warning: {diagnostic}");
        }
    }
    let engine = runtime.engine().clone();
    engine.block_on(async move {
        let listener = TcpListener::bind(&address)
            .await
            .with_context(|| format!("cannot listen on {address}"))?;
        eprintln!(
            "qt serve: listening on http://{}",
            listener
                .local_addr()
                .map(|a| a.to_string())
                .unwrap_or(address)
        );
        serve(server, listener, shutdown_signal()).await
    })
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(term) => term,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    eprintln!("qt serve: shutting down");
}
