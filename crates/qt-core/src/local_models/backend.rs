//! The `local` provider: models of `settings.localModels` workers, streamed
//! through the OpenAI-compatible transport while their worker is leased.

use anyhow::Result;
use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::{LocalModel, LocalModels, LocalModelsConfig, WorkerConfig};
use crate::catalog::{Cost, ModelSpec};
use crate::config::{AgentHome, Settings};
use crate::message::AssistantMessage;
use crate::provider::{
    ModelInfo, PartialMessage, ProviderBackend, ProviderConfig, ProviderKind, Request, StreamEvent,
};

pub const PROVIDER_ID: &str = "local";

/// Provider backend over a [`LocalModels`] supervisor.
pub struct LocalModelsBackend {
    models: LocalModels,
    home: AgentHome,
}

impl LocalModelsBackend {
    pub fn new(models: LocalModels, home: AgentHome) -> Self {
        Self { models, home }
    }

    pub fn models(&self) -> &LocalModels {
        &self.models
    }

    /// Parse the settings and hand the result to the supervisor.
    pub fn refresh(&self, settings: &Settings) -> std::sync::Arc<LocalModelsConfig> {
        let config = LocalModelsConfig::from_settings(settings.raw(), self.home.root());
        for diagnostic in &config.diagnostics {
            tracing::warn!(target: "qt_core::local_models", "{diagnostic}");
        }
        self.models.set_config(config);
        self.models.config()
    }
}

/// Chat-completions compat shared by llama.cpp and Strata (Ollama's set).
fn worker_compat(worker: &WorkerConfig) -> Map<String, Value> {
    let mut compat = crate::ollama::compat();
    compat.extend(worker.compat.clone());
    compat
}

/// The catalog record qt uses for a local model (public id).
pub fn model_spec(worker: &WorkerConfig, model: &LocalModel) -> ModelSpec {
    let mut metadata = Map::new();
    metadata.insert(
        "localModels".into(),
        json!({ "worker": worker.id, "kind": worker.kind, "output": model.output }),
    );
    ModelSpec {
        provider: PROVIDER_ID.into(),
        id: model.id.clone(),
        name: if model.name.is_empty() {
            format!("{} · {}", model.id, worker.id)
        } else {
            model.name.clone()
        },
        api: ProviderKind::OpenAiCompletions.api_name().into(),
        base_url: format!("{}/v1", worker.base_url),
        reasoning: model.reasoning,
        input: model.input.clone(),
        image_generation: model.image_generation(),
        cost: Cost::default(),
        context_window: model.context_window,
        max_tokens: model.max_tokens,
        compat: worker_compat(worker),
        api_key: worker.api_key.clone(),
        timeout_ms: Some(worker.request_timeout_ms),
        metadata,
        ..ModelSpec::default()
    }
}

/// Models qt can converse with or generate images from (speech-only
/// models are served by the HTTP gateway alone).
fn usable(model: &LocalModel) -> bool {
    model.outputs_text() || model.image_generation()
}

impl ProviderBackend for LocalModelsBackend {
    fn name(&self) -> &str {
        PROVIDER_ID
    }

    fn providers(&self, settings: &Settings) -> Vec<ProviderConfig> {
        let config = self.refresh(settings);
        let specs: Vec<ModelSpec> = config
            .workers
            .iter()
            .flat_map(|w| {
                w.models
                    .iter()
                    .filter(|m| usable(m))
                    .map(move |m| model_spec(w, m))
            })
            .collect();
        if specs.is_empty() {
            return Vec::new();
        }
        vec![ProviderConfig {
            id: PROVIDER_ID.into(),
            label: "Local models".into(),
            kind: ProviderKind::OpenAiCompletions,
            local: true,
            models: std::sync::Arc::new(specs),
            ..ProviderConfig::default()
        }]
    }

    fn list_models<'a>(
        &'a self,
        provider: &'a ProviderConfig,
        _settings: &'a Settings,
    ) -> BoxFuture<'a, Result<Vec<ModelInfo>>> {
        Box::pin(async move {
            Ok(provider
                .models
                .iter()
                .map(|spec| ModelInfo::from_spec(PROVIDER_ID, spec))
                .collect())
        })
    }

    fn stream<'a>(
        &'a self,
        provider: &'a ProviderConfig,
        request: &'a Request,
        cancel: &'a CancellationToken,
        on_event: &'a mut (dyn FnMut(StreamEvent) + Send),
    ) -> BoxFuture<'a, AssistantMessage> {
        Box::pin(async move {
            let fail = |message: String| {
                PartialMessage::new(provider, &request.model).finish_error(message)
            };
            let config = self.models.config();
            let Some((worker, model)) = config.find_model(&request.model) else {
                return fail(format!(
                    "Unknown local model '{}'; configure it under localModels.workers",
                    request.model
                ));
            };
            let lease = tokio::select! {
                lease = self.models.acquire_routed(worker) => lease,
                () = cancel.cancelled() => {
                    return PartialMessage::new(provider, &request.model).finish_aborted();
                }
            };
            let _lease = match lease {
                Ok(lease) => lease,
                Err(error) => return fail(format!("{error:#}")),
            };
            let mut spec = model_spec(worker, model);
            spec.id = model.upstream_id().unwrap_or(&model.id).to_string();
            let mut upstream = request.clone();
            upstream.model = spec.id.clone();
            upstream.model_spec = Some(spec);
            let mut transport = provider.clone();
            transport.backend = None;
            transport.base_url = format!("{}/v1", worker.base_url);
            transport.api_key = worker.api_key.clone();
            transport.retry.timeout_ms = worker.request_timeout_ms;
            let mut message = crate::provider::stream(
                self.models.http(),
                &transport,
                &upstream,
                cancel,
                on_event,
            )
            .await;
            message.provider = PROVIDER_ID.into();
            message.model = model.id.clone();
            message
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{ContentBlock, Message, StopReason};
    use crate::provider::test_server::{MockResponse, serve, sse_data};

    fn settings_with(home: &std::path::Path, local: Value) -> Settings {
        std::fs::create_dir_all(home).unwrap();
        std::fs::write(
            home.join("settings.json"),
            json!({ "localModels": local }).to_string(),
        )
        .unwrap();
        Settings::load(&AgentHome::new(home)).unwrap()
    }

    #[tokio::test]
    async fn streams_through_leased_worker_with_upstream_id() {
        let chunk = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
        let (base, requests) = serve(vec![
            MockResponse::json(200, r#"{"object":"list","data":[]}"#),
            MockResponse::sse(format!(
                "{}data: [DONE]\n\n",
                sse_data(&[
                    chunk(json!({"content": "hi"})),
                    json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
                           "usage": {"prompt_tokens": 3, "completion_tokens": 1}})
                ])
            )),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let settings = settings_with(
            dir.path(),
            json!({"workers": [
                {"id": "strata", "kind": "attach", "baseUrl": base,
                 "models": [{"id": "qwen4-strata", "upstream": "pack-id", "reasoning": true}]},
                {"id": "tts", "kind": "attach", "baseUrl": "http://127.0.0.1:9",
                 "models": [{"id": "voice", "output": ["audio"]}]}
            ]}),
        );
        let backend = LocalModelsBackend::new(
            LocalModels::new(reqwest::Client::new()),
            AgentHome::new(dir.path()),
        );
        let providers = backend.providers(&settings);
        assert_eq!(providers.len(), 1);
        let ids: Vec<&str> = providers[0].models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            ["qwen4-strata"],
            "speech-only models are not chat models"
        );

        let request = Request {
            model: "qwen4-strata".into(),
            messages: vec![Message::user_text("hello")],
            ..Request::default()
        };
        let mut events = Vec::new();
        let message = backend
            .stream(
                &providers[0],
                &request,
                &CancellationToken::new(),
                &mut |e| events.push(e),
            )
            .await;
        assert_eq!(
            message.stop_reason,
            StopReason::Stop,
            "{:?}",
            message.error_message
        );
        assert_eq!(message.provider, "local");
        assert_eq!(message.model, "qwen4-strata");
        assert!(matches!(&message.content[..], [ContentBlock::Text { text }] if text == "hi"));
        let recorded = requests.lock().unwrap().clone();
        assert_eq!(recorded[0].path, "/v1/models");
        assert_eq!(recorded[1].path, "/v1/chat/completions");
        assert_eq!(recorded[1].json()["model"], "pack-id");
        assert!(
            !backend.models().busy(),
            "lease released after the response"
        );
    }

    #[tokio::test]
    async fn unknown_model_and_cancel_are_messages() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LocalModelsBackend::new(LocalModels::default(), AgentHome::new(dir.path()));
        let provider = ProviderConfig {
            id: PROVIDER_ID.into(),
            ..ProviderConfig::default()
        };
        let request = Request {
            model: "missing".into(),
            ..Request::default()
        };
        let message = backend
            .stream(&provider, &request, &CancellationToken::new(), &mut |_| {})
            .await;
        assert_eq!(message.stop_reason, StopReason::Error);
        assert!(
            message
                .error_message
                .unwrap()
                .contains("Unknown local model")
        );
    }
}
