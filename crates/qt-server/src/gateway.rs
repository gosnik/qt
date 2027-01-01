//! The local model gateway: `/v1/models` and `/v1/*` (plus any other path a
//! worker claims, such as `/sdapi/`) routed to supervised workers, as
//! ai-stack's `inference/gateway.py` did on port 8080.

use std::sync::Arc;

use futures::StreamExt as _;
use hyper::body::{Bytes, Frame, Incoming};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use qt_core::local_models::{LocalModel, LocalModels, LocalModelsConfig, Upstream, WorkerConfig};
use serde_json::{Map, Value, json};

use crate::http::{self, Body};
use crate::image_edit_media;
use crate::media_assets::MediaAssets;
use crate::model_media;

/// Headers that describe one hop and are never forwarded.
const HOP_HEADERS: [&str; 11] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "upgrade",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "content-encoding",
];

pub struct Gateway {
    models: LocalModels,
    upstream_url: Option<String>,
    max_body_bytes: usize,
    /// Strip the server's own credentials before forwarding.
    strip_auth: bool,
    media_assets: Option<Arc<MediaAssets>>,
}

/// Where one request goes.
#[derive(Debug, PartialEq)]
enum Target<'a> {
    Worker {
        worker: &'a WorkerConfig,
        model: Option<&'a LocalModel>,
        named: bool,
    },
    Upstream,
}

impl Gateway {
    pub fn new(
        models: LocalModels,
        upstream_url: Option<String>,
        max_body_bytes: usize,
        strip_auth: bool,
    ) -> Self {
        Self {
            models,
            upstream_url,
            max_body_bytes,
            strip_auth,
            media_assets: None,
        }
    }

    pub(crate) fn with_media_assets(mut self, assets: Arc<MediaAssets>) -> Self {
        self.media_assets = Some(assets);
        self
    }

    pub fn models(&self) -> &LocalModels {
        &self.models
    }

    /// `GET /v1/models` in the ai-stack gateway's shape.
    pub fn model_list(&self) -> Value {
        let config = self.models.config();
        let data: Vec<Value> = config
            .workers
            .iter()
            .flat_map(|w| {
                w.models.iter().map(move |m| {
                    let mut entry = json!({
                        "id": m.id,
                        "object": "model",
                        "owned_by": "local",
                        "architecture": {
                            "input_modalities": m.input,
                            "output_modalities": m.output,
                        },
                        "worker": w.id,
                    });
                    if self.media_assets.is_some() {
                        entry["media"] = if w.id == "magi2" {
                            json!({
                                "endpoint": "/v1/videos/generations",
                                "uploads": "/v1/assets",
                                "jobs": "/v1/jobs",
                                "first_frame": "image",
                                "guide_audio": "audio",
                                "references": {"ordered": true, "image": 50, "video": 10, "audio": 10},
                            })
                        } else if w.id == "stable-audio-3"
                            && w.claims("/v1/audio/sound-effects").is_some()
                        {
                            json!({
                                "endpoint": "/v1/audio/sound-effects",
                                "jobs": "/v1/jobs",
                                "prompt": true,
                                "duration": {"min": 1, "max": 380, "default": 3},
                                "seed": {"min": 0, "max": 4294967295_u64},
                                "response_format": "wav",
                            })
                        } else if w.id == "voxcpm" {
                            json!({
                                "endpoint": "/v1/audio/speech",
                                "uploads": "/v1/assets",
                                "voice": "default",
                                "instructions": true,
                                "response_format": "wav",
                                "reference_audio": "audio",
                                "prompt_audio": "audio",
                                "prompt_audio_requires": "prompt_text",
                            })
                        } else if w.id == "speech" && w.claims("/v1/audio/speech").is_some() {
                            json!({
                                "uploads": "/v1/assets",
                                "reference_field": "asset_id",
                                "endpoint": "/v1/audio/speech",
                                "voice": "named",
                                "language": "named",
                                "instructions": true,
                                "response_format": "wav",
                            })
                        } else if matches!(
                            w.id.as_str(),
                            qt_core::workflow::providers::supra::WORKER
                                | qt_core::workflow::providers::supra::BUNDLE_WORKER
                        )
                            && w.claims(qt_core::workflow::providers::supra::ROUTE).is_some()
                        {
                            json!({
                                "endpoint": qt_core::workflow::providers::supra::ROUTE,
                                "uploads": "/v1/assets",
                                "jobs": "/v1/jobs",
                                "bundle": qt_core::workflow::providers::supra::BUNDLE_MIME,
                            })
                        } else if w.id == qt_core::workflow::providers::supra::PREPARE_WORKER
                            && w.claims(qt_core::workflow::providers::supra::PREPARE_ROUTE).is_some()
                        {
                            json!({
                                "endpoint": qt_core::workflow::providers::supra::PREPARE_ROUTE,
                                "uploads": "/v1/assets",
                                "jobs": "/v1/jobs",
                                "image": "image",
                                "result": qt_core::workflow::providers::supra::PREPARE_RESULT_MIME,
                            })
                        } else if w.id == qt_core::workflow::providers::turnaround::WORKER
                            && w.claims(qt_core::workflow::providers::turnaround::ROUTE).is_some()
                        {
                            json!({
                                "endpoint": qt_core::workflow::providers::turnaround::ROUTE,
                                "uploads": "/v1/assets",
                                "jobs": "/v1/jobs",
                                "views": qt_core::workflow::providers::turnaround::BUNDLE_MIME,
                            })
                        } else {
                            json!({"uploads": "/v1/assets", "reference_field": "asset_id"})
                        };
                    }
                    if m.outputs_text() {
                        entry["context_length"] = json!(m.context_window);
                    }
                    entry
                })
            })
            .collect();
        json!({ "object": "list", "data": data })
    }

    pub async fn handle(&self, request: Request<Incoming>) -> Response<Body> {
        if request.method() == Method::GET && request.uri().path() == "/v1/models" {
            return http::json(StatusCode::OK, &self.model_list());
        }
        let (parts, body) = request.into_parts();
        let body = match http::read_body(body, self.max_body_bytes).await {
            Ok(body) => body,
            Err((status, message)) => return http::error(status, message),
        };
        self.handle_buffered(parts, body, false).await
    }

    pub(crate) async fn handle_buffered(
        &self,
        mut parts: hyper::http::request::Parts,
        body: Bytes,
        local_only: bool,
    ) -> Response<Body> {
        let path = parts.uri.path().to_string();
        let path_and_query = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| path.clone());
        let is_json = parts
            .headers
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next().unwrap_or("").trim() == "application/json");
        let mut payload = None;
        if is_json && !body.is_empty() {
            match serde_json::from_slice::<Value>(&body) {
                Ok(Value::Object(map)) => payload = Some(map),
                _ => return http::error(StatusCode::BAD_REQUEST, "Invalid JSON object"),
            }
        }
        let named = match payload.as_ref().and_then(|p| p.get("model")) {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.clone()),
            Some(_) => return http::error(StatusCode::BAD_REQUEST, "model must be a string"),
        };
        let uses_assets = payload
            .as_ref()
            .is_some_and(|map| map.values().any(model_media::contains_asset));
        let config = self.models.config();
        let target = match route(
            &config,
            &path,
            named.as_deref(),
            !local_only && !uses_assets && self.upstream_url.is_some(),
        ) {
            Ok(target) => target,
            Err((status, message)) => return http::error(status, message),
        };
        match target {
            Target::Upstream => {
                let base = self.upstream_url.clone().unwrap_or_default();
                self.forward(&parts, &base, &path_and_query, body, None, None)
                    .await
            }
            Target::Worker {
                worker,
                model,
                named,
            } => {
                let magi_media = worker.id == "magi2"
                    && path == "/v1/videos/generations"
                    && payload.as_ref().is_some_and(|map| {
                        ["first_frame", "guide_audio", "references"]
                            .iter()
                            .any(|key| map.contains_key(*key))
                    });
                let vox_media = worker.id == "voxcpm"
                    && path == "/v1/audio/speech"
                    && payload.as_ref().is_some_and(|map| {
                        ["reference_audio", "prompt_audio"]
                            .iter()
                            .any(|key| map.contains_key(*key))
                    });
                let supra_prepare_media = worker.id
                    == qt_core::workflow::providers::supra::PREPARE_WORKER
                    && path == qt_core::workflow::providers::supra::PREPARE_ROUTE;
                let image_edit = uses_assets
                    && path == "/v1/images/edits"
                    && matches!(
                        worker.id.as_str(),
                        "image" | "flux2" | "pornworks-sdxl" | "pornworks-pony"
                    );
                let resolve = uses_assets || magi_media || vox_media || supra_prepare_media;
                if resolve && !image_edit {
                    let Some(assets) = &self.media_assets else {
                        return http::error(
                            StatusCode::BAD_REQUEST,
                            "Media uploads are unavailable",
                        );
                    };
                    if let Some(map) = &mut payload
                        && let Err((status, message)) = model_media::resolve(
                            map,
                            assets,
                            &worker.id,
                            &path,
                            self.max_body_bytes.saturating_sub(body.len()),
                        )
                        .await
                    {
                        return http::error(status, message);
                    }
                }
                let body = match payload {
                    Some(mut payload) if model.is_some() || resolve => {
                        if let Some(model) = model {
                            rewrite(&mut payload, model, named);
                        }
                        if image_edit {
                            let Some(assets) = &self.media_assets else {
                                return http::error(
                                    StatusCode::BAD_REQUEST,
                                    "Media uploads are unavailable",
                                );
                            };
                            match image_edit_media::multipart(assets, &payload, self.max_body_bytes)
                                .await
                            {
                                Ok((content_type, bytes)) => {
                                    parts
                                        .headers
                                        .insert(hyper::header::CONTENT_TYPE, content_type);
                                    bytes
                                }
                                Err((status, message)) => return http::error(status, message),
                            }
                        } else {
                            Bytes::from(Value::Object(payload).to_string())
                        }
                    }
                    _ => body,
                };
                if resolve && body.len() > self.max_body_bytes {
                    return http::error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Resolved request exceeds the worker request limit",
                    );
                }
                let lease = match self.models.acquire_routed(worker).await {
                    Ok(lease) => lease,
                    Err(error) => {
                        tracing::warn!(target: "qt_server::gateway", worker = %worker.id, "{error:#}");
                        return http::error(StatusCode::SERVICE_UNAVAILABLE, format!("{error:#}"));
                    }
                };
                self.forward(
                    &parts,
                    &worker.base_url,
                    &path_and_query,
                    body,
                    worker.api_key.as_deref(),
                    Some(lease),
                )
                .await
            }
        }
    }

    async fn forward(
        &self,
        parts: &hyper::http::request::Parts,
        base: &str,
        path_and_query: &str,
        body: Bytes,
        api_key: Option<&str>,
        lease: Option<qt_core::local_models::Lease>,
    ) -> Response<Body> {
        let url = format!("{base}{path_and_query}");
        let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())
            .unwrap_or(reqwest::Method::GET);
        let mut headers = forward_headers(&parts.headers, self.strip_auth);
        headers.insert(
            HeaderName::from_static("accept-encoding"),
            HeaderValue::from_static("identity"),
        );
        let mut request = self
            .models
            .http()
            .request(method, &url)
            .headers(headers)
            .body(body);
        if let Some(key) = api_key {
            request = request.bearer_auth(key);
        }
        let upstream = match request.send().await {
            Ok(upstream) => upstream,
            Err(error) => {
                tracing::warn!(target: "qt_server::gateway", %url, "{error}");
                return http::error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Local model gateway unavailable",
                );
            }
        };
        let status =
            StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers = forward_headers(upstream.headers(), false);
        // The lease (exclusive GPU group) lives until the body is consumed
        // or the client goes away; dropping the upstream connection stops
        // generation in Strata and llama.cpp.
        let chunks = upstream.bytes_stream().map(move |chunk| {
            let _held = &lease;
            chunk.map(Frame::data).map_err(std::io::Error::other)
        });
        let mut response = Response::new(http::stream(chunks));
        *response.status_mut() = status;
        *response.headers_mut() = headers;
        response
    }
}

fn forward_headers(headers: &HeaderMap, strip_auth: bool) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (name, value) in headers {
        let lower = name.as_str();
        if HOP_HEADERS.contains(&lower) {
            continue;
        }
        if strip_auth && matches!(lower, "authorization" | "x-api-key") {
            continue;
        }
        out.append(name.clone(), value.clone());
    }
    out
}

/// Pick the worker for `path` and the requested model.
fn route<'a>(
    config: &'a LocalModelsConfig,
    path: &str,
    named: Option<&str>,
    has_upstream: bool,
) -> Result<Target<'a>, (StatusCode, String)> {
    match named {
        Some(name) => match config.find_model(name) {
            Some((worker, model)) if config.worker_accepts(worker, path) => Ok(Target::Worker {
                worker,
                model: Some(model),
                named: true,
            }),
            Some((worker, model)) => {
                let expected: Vec<&str> = config
                    .worker_for_path(path)
                    .map(|w| w.models.iter().map(|m| m.id.as_str()).collect())
                    .unwrap_or_default();
                Err((
                    StatusCode::BAD_REQUEST,
                    format!(
                        "Model '{}' (worker '{}') does not serve {path}; expected one of {expected:?}",
                        model.id, worker.id
                    ),
                ))
            }
            None if has_upstream => Ok(Target::Upstream),
            None => Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "Unknown model '{name}'; available: {:?}",
                    config
                        .workers
                        .iter()
                        .flat_map(|w| w.models.iter().map(|m| m.id.as_str()))
                        .collect::<Vec<_>>()
                ),
            )),
        },
        None => match config.worker_for_path(path) {
            Some(worker) => Ok(Target::Worker {
                worker,
                model: worker.default_model(),
                named: false,
            }),
            None if has_upstream => Ok(Target::Upstream),
            None => Err((
                StatusCode::NOT_FOUND,
                format!("No local worker serves {path}"),
            )),
        },
    }
}

/// Apply the model's upstream id and request defaults to a JSON body.
fn rewrite(payload: &mut Map<String, Value>, model: &LocalModel, named: bool) {
    match &model.upstream {
        Upstream::Strip => {
            payload.remove("model");
        }
        Upstream::Rename(id) => {
            payload.insert("model".into(), Value::String(id.clone()));
        }
        // An alias the client named goes through as given.
        Upstream::Same if named => {}
        Upstream::Same => {
            payload.insert("model".into(), Value::String(model.id.clone()));
        }
    }
    for (key, value) in &model.request_defaults {
        payload.entry(key.clone()).or_insert_with(|| value.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> LocalModelsConfig {
        LocalModelsConfig::parse(
            &json!({"workers": [
                {"id": "text", "port": 1, "models": [{"id": "qwen4", "default": true}, "qwen4-abliterated"]},
                {"id": "strata", "port": 2, "models": [{"id": "qwen4-strata", "upstream": "pack"}]},
                {"id": "image", "port": 3, "paths": ["/v1/images/", "/sdapi/"],
                 "models": [{"id": "flux3-klein", "upstream": null, "output": ["image"],
                             "requestDefaults": {"size": "1024x1024"}}]},
                {"id": "speech", "port": 4, "paths": ["/v1/audio/speech"],
                 "models": [{"id": "qwen3-tts", "output": ["audio"], "aliases": ["Qwen/TTS"]}]}
            ]}),
            std::path::Path::new("/h"),
        )
    }

    fn worker_id<'a>(target: &Target<'a>) -> (&'a str, Option<&'a str>) {
        match target {
            Target::Worker { worker, model, .. } => {
                (worker.id.as_str(), model.map(|m| m.id.as_str()))
            }
            Target::Upstream => ("<upstream>", None),
        }
    }

    #[test]
    fn advertises_audio_contracts_for_configured_workers() {
        let config = LocalModelsConfig::parse(
            &json!({"workers": [
                {"id": "stable-audio-3", "port": 1, "paths": ["/v1/audio/sound-effects"],
                 "models": [{"id": "stable-audio-3-medium", "input": ["text"], "output": ["audio"]}]},
                {"id": "speech", "port": 2, "paths": ["/v1/audio/speech"],
                 "models": [{"id": "qwen3-tts", "output": ["audio"]}]},
                {"id": "voxcpm", "port": 3, "paths": ["/v1/audio/speech"],
                 "models": [{"id": "voxcpm2", "output": ["audio"]}]}
            ]}),
            std::path::Path::new("/h"),
        );
        let models = LocalModels::with_config(reqwest::Client::new(), config);
        let gateway = Gateway::new(models, None, 4096, true).with_media_assets(Arc::new(
            MediaAssets::new(std::path::PathBuf::from("/unused"), 4096),
        ));
        let list = gateway.model_list();
        let media = |id: &str| {
            list["data"]
                .as_array()
                .unwrap()
                .iter()
                .find(|model| model["id"] == id)
                .unwrap()["media"]
                .clone()
        };
        let effects = media("stable-audio-3-medium");
        assert_eq!(effects["endpoint"], "/v1/audio/sound-effects");
        assert_eq!(effects["jobs"], "/v1/jobs");
        assert_eq!(
            effects["duration"],
            json!({"min": 1, "max": 380, "default": 3})
        );
        assert_eq!(effects["seed"]["max"], 4294967295_u64);
        assert_eq!(media("qwen3-tts")["voice"], "named");
        assert_eq!(media("voxcpm2")["voice"], "default");
        assert_eq!(media("voxcpm2")["prompt_audio_requires"], "prompt_text");
        assert_eq!(
            route(
                &gateway.models.config(),
                "/v1/audio/sound-effects",
                Some("stable-audio-3-medium"),
                false
            )
            .map(|target| worker_id(&target)),
            Ok(("stable-audio-3", Some("stable-audio-3-medium")))
        );
    }

    #[test]
    fn routes_like_the_ai_stack_gateway() {
        let config = config();
        let r = |path, model| route(&config, path, model, false).map(|t| worker_id(&t));
        assert_eq!(r("/v1/chat/completions", None), Ok(("text", Some("qwen4"))));
        assert_eq!(
            r("/v1/chat/completions", Some("qwen4-strata")),
            Ok(("strata", Some("qwen4-strata")))
        );
        assert_eq!(
            r("/v1/images/generations", None),
            Ok(("image", Some("flux3-klein")))
        );
        assert_eq!(
            r("/v1/audio/speech", Some("Qwen/TTS")),
            Ok(("speech", Some("qwen3-tts")))
        );
        let (status, message) = r("/v1/images/generations", Some("qwen4")).unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("flux3-klein"), "{message}");
        assert_eq!(
            r("/v1/chat/completions", Some("nope")).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(r("/other", None).unwrap_err().0, StatusCode::NOT_FOUND);
        let upstream = route(&config, "/v1/chat/completions", Some("gpt-x"), true).unwrap();
        assert_eq!(upstream, Target::Upstream);
    }

    #[test]
    fn rewrites_models_and_defaults() {
        let config = config();
        let (_, strata) = config.find_model("qwen4-strata").unwrap();
        let mut payload = json!({"model": "qwen4-strata"})
            .as_object()
            .unwrap()
            .clone();
        rewrite(&mut payload, strata, true);
        assert_eq!(payload["model"], "pack");

        let (_, flux) = config.find_model("flux3-klein").unwrap();
        let mut payload = json!({"prompt": "cat", "size": "512x512", "model": "flux3-klein"})
            .as_object()
            .unwrap()
            .clone();
        rewrite(&mut payload, flux, true);
        assert_eq!(
            Value::Object(payload),
            json!({"prompt": "cat", "size": "512x512"})
        );
        let mut payload = Map::new();
        rewrite(&mut payload, flux, false);
        assert_eq!(payload["size"], "1024x1024");

        let (_, qwen) = config.find_model("qwen4").unwrap();
        let mut payload = Map::new();
        rewrite(&mut payload, qwen, false);
        assert_eq!(payload["model"], "qwen4");
        let (_, tts) = config.find_model("Qwen/TTS").unwrap();
        let mut payload = json!({"model": "Qwen/TTS"}).as_object().unwrap().clone();
        rewrite(&mut payload, tts, true);
        assert_eq!(payload["model"], "Qwen/TTS");
    }

    #[test]
    fn strips_hop_and_server_auth_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("x"));
        headers.insert("authorization", HeaderValue::from_static("Bearer server"));
        headers.insert("x-api-key", HeaderValue::from_static("server"));
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        let out = forward_headers(&headers, true);
        assert_eq!(out.len(), 1);
        assert!(out.contains_key("content-type"));
        assert_eq!(forward_headers(&headers, false).len(), 3);
    }
}
