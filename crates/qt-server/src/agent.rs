//! ai-stack's task API (`/run`, `/stream`, `/sessions`, `/usage`) on top of
//! qt conversations: every task is a full qt agent turn with tools in the
//! server's working directory, and sessions are Pi session files.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use hyper::body::{Bytes, Frame};
use hyper::{Response, StatusCode, header};
use qt_core::agent::AgentEvent;
use qt_core::engine::Conversation;
use qt_core::message::{Message, StopReason};
use qt_core::provider::{ModelRef, StreamEvent};
use qt_core::session::EntryKind;
use qt_runtime::{AttachOptions, Runtime};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::config::{AgentConfig, ROUTES};
use crate::http::{self, Body};
use crate::routing::{self, Routing};

/// Custom session entry recording each task (for `GET /sessions/{id}`).
pub const TASK_ENTRY: &str = "qt-server-task";
/// Tool output sent in `tool` stream events.
const TOOL_OUTPUT_LIMIT: usize = 2000;

#[derive(Debug, Clone, Deserialize)]
pub struct TaskRequest {
    pub task: String,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// qt extension: `provider/id` or a local model id; skips routing.
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq)]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    cost_usd: f64,
    calls: u64,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub route: String,
    pub model: String,
    pub final_response: String,
    pub session_id: Option<String>,
    pub error: Option<String>,
}

pub struct Agent {
    runtime: Runtime,
    config: AgentConfig,
    /// Tasks run one at a time (one GPU, one working tree).
    run_lock: tokio::sync::Mutex<()>,
    sessions: Mutex<HashMap<String, Conversation>>,
    usage: Mutex<BTreeMap<String, ModelUsage>>,
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(f).await {
        Ok(value) => value,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// SSE frame `data: <json>\n\n`.
pub fn sse(value: &Value) -> Bytes {
    Bytes::from(format!("data: {value}\n\n"))
}

impl Agent {
    pub fn new(runtime: Runtime, config: AgentConfig) -> Self {
        runtime.engine().set_cloud_request_filter(
            config
                .redact_cloud
                .then(|| qt_core::provider::RequestFilter::new(routing::redact_request)),
        );
        Self {
            runtime,
            config,
            run_lock: tokio::sync::Mutex::new(()),
            sessions: Mutex::default(),
            usage: Mutex::default(),
        }
    }

    fn engine(&self) -> &qt_core::engine::Engine {
        self.runtime.engine()
    }

    fn resolve(&self, name: &str) -> Result<ModelRef, String> {
        routing::resolve_model(self.engine(), &self.runtime.local_models().config(), name)
    }

    /// Validate the configured models once at startup.
    pub fn diagnostics(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut check = |label: String, name: &str| {
            if let Err(e) = self.resolve(name) {
                out.push(format!("{label}: {e}"));
            }
        };
        if let Some(model) = &self.config.model {
            check("server.agent.model".into(), model);
        }
        if let Some(model) = &self.config.classifier_model {
            check("server.agent.classifierModel".into(), model);
        }
        for (route, model) in &self.config.routes {
            check(format!("server.agent.routes.{route}"), model);
        }
        out
    }

    fn default_model(&self) -> Option<ModelRef> {
        self.config
            .model
            .as_deref()
            .and_then(|m| self.resolve(m).ok())
            .or_else(|| self.engine().default_model())
    }

    // ----- sessions ----------------------------------------------------------

    pub async fn create_session(&self) -> Result<String, String> {
        let engine = self.engine().clone();
        let model = self.default_model();
        let conversation = blocking(move || engine.new_conversation(model)).await;
        let id = conversation.session_id();
        let _ = conversation
            .append_custom_entry("qt-server-session", Some(json!({ "created_at": now() })));
        self.sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.clone(), conversation);
        Ok(id)
    }

    async fn session(&self, id: &str) -> Result<Conversation, (StatusCode, String)> {
        if !valid_session_id(id) {
            return Err((StatusCode::NOT_FOUND, "Session not found".into()));
        }
        if let Some(found) = self
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
        {
            return Ok(found);
        }
        let engine = self.engine().clone();
        let wanted = id.to_string();
        let opened = blocking(move || {
            let path = engine.resolve_session(&wanted).ok()?;
            let conversation = engine.open_conversation(&path).ok()?;
            // A prefix match is not the session the client asked for.
            (conversation.session_id() == wanted).then_some(conversation)
        })
        .await
        .ok_or((StatusCode::NOT_FOUND, "Session not found".to_string()))?;
        self.sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_string(), opened.clone());
        Ok(opened)
    }

    pub async fn list_sessions(&self) -> Value {
        let engine = self.engine().clone();
        let mut summaries = blocking(move || engine.sessions()).await;
        summaries.sort_by_key(|s| std::cmp::Reverse(s.modified));
        let mut listed: Vec<Value> = summaries
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "created_at": s.created,
                    "updated_at": chrono::DateTime::<chrono::Utc>::from(s.modified)
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    "entry_count": s.message_count,
                    "title": s.title,
                })
            })
            .collect();
        // Created through the API but without a task yet (not on disk).
        let pending: Vec<Value> = self
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .filter(|c| !summaries.iter().any(|s| s.id == c.session_id()))
            .map(|c| {
                let header = c.session_header();
                json!({"id": c.session_id(), "created_at": header.timestamp,
                       "updated_at": header.timestamp, "entry_count": 0, "title": ""})
            })
            .collect();
        listed.splice(0..0, pending);
        json!({ "sessions": listed })
    }

    pub async fn describe_session(&self, id: &str) -> Result<Value, (StatusCode, String)> {
        let conversation = self.session(id).await?;
        let header = conversation.session_header();
        let entries = conversation.entries();
        let tasks: Vec<Value> = entries
            .iter()
            .filter_map(|e| match &e.kind {
                EntryKind::Custom {
                    custom_type,
                    data: Some(data),
                } if custom_type == TASK_ENTRY => Some(json!({
                    "task": data.get("task").cloned().unwrap_or(Value::Null),
                    "route": data.get("route").cloned().unwrap_or(Value::Null),
                    "model": data.get("model").cloned().unwrap_or(Value::Null),
                    "timestamp": e.timestamp,
                })),
                _ => None,
            })
            .collect();
        let updated = entries
            .last()
            .map(|e| e.timestamp.clone())
            .unwrap_or_else(|| header.timestamp.clone());
        Ok(json!({
            "id": conversation.session_id(),
            "created_at": header.timestamp,
            "updated_at": updated,
            "entry_count": tasks.len(),
            "entries": tasks,
            "name": conversation.name(),
            "model": conversation.model().map(|m| m.to_string()),
        }))
    }

    // ----- usage -------------------------------------------------------------

    fn record_usage(&self, message: &qt_core::message::AssistantMessage) {
        let key = format!("{}/{}", message.provider, message.model);
        let mut usage = self.usage.lock().unwrap_or_else(|p| p.into_inner());
        let entry = usage.entry(key).or_default();
        entry.input_tokens += message.usage.input_tokens;
        entry.output_tokens += message.usage.output_tokens;
        entry.cost_usd += message.usage.total_cost_usd;
        entry.calls += 1;
    }

    /// ai-stack `usage_tracker.totals()`.
    pub fn usage(&self) -> Value {
        let usage = self.usage.lock().unwrap_or_else(|p| p.into_inner());
        let by_model: serde_json::Map<String, Value> = usage
            .iter()
            .map(|(model, u)| {
                (
                    model.clone(),
                    json!({"input_tokens": u.input_tokens, "output_tokens": u.output_tokens,
                           "cost_usd": u.cost_usd, "calls": u.calls}),
                )
            })
            .collect();
        let total_cost: f64 = usage.values().map(|u| u.cost_usd).sum();
        json!({
            "total_input_tokens": usage.values().map(|u| u.input_tokens).sum::<u64>(),
            "total_output_tokens": usage.values().map(|u| u.output_tokens).sum::<u64>(),
            "total_cost_usd": (total_cost * 1e6).round() / 1e6,
            "total_calls": usage.values().map(|u| u.calls).sum::<u64>(),
            "by_model": by_model,
        })
    }

    pub fn reset_usage(&self) {
        self.usage.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    // ----- tasks -------------------------------------------------------------

    /// Run one task, reporting progress through `emit` (ai-stack's SSE event
    /// shapes). `emit` returns `false` once the client has gone away, which
    /// aborts the run.
    pub async fn execute(
        &self,
        request: TaskRequest,
        emit: &mut (dyn FnMut(Value) -> bool + Send),
    ) -> Result<Outcome, (StatusCode, String)> {
        let task = request.task.trim().to_string();
        if task.is_empty() {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "task must not be empty".into(),
            ));
        }
        let _running = self.run_lock.lock().await;
        let (conversation, persistent) = match &request.session_id {
            Some(id) => (self.session(id).await?, true),
            None => {
                let engine = self.engine().clone();
                let model = self.default_model();
                (
                    blocking(move || engine.new_ephemeral_conversation(model)).await,
                    false,
                )
            }
        };
        let cancel = CancellationToken::new();

        // Route: an explicit model, the classifier, or the default.
        let (routing, model) = match &request.model {
            Some(name) => {
                let model = self
                    .resolve(name)
                    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
                (None, Some(model))
            }
            None => match &self.config.classifier_model {
                Some(classifier) => {
                    emit(json!({"type": "status", "node": "classify"}));
                    let routing = match self.resolve(classifier) {
                        Ok(classifier) => {
                            routing::classify(self.engine(), &classifier, &task, &cancel).await
                        }
                        Err(e) => Routing::local(e),
                    };
                    emit(
                        json!({"type": "status", "node": "classified", "route": routing.route,
                                "files": routing.suggested_files, "reason": routing.reason,
                                "confidence": routing.confidence}),
                    );
                    let model = self
                        .config
                        .routes
                        .get(&routing.route)
                        .or_else(|| self.config.routes.get(ROUTES[0]))
                        .and_then(|m| self.resolve(m).ok())
                        .or_else(|| self.default_model());
                    (Some(routing), model)
                }
                None => (None, self.default_model().or_else(|| conversation.model())),
            },
        };
        let Some(model) = model else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "No model configured: set server.agent.model or a default model".into(),
            ));
        };
        let local = routing::is_local(self.engine(), &model);
        let route = routing
            .as_ref()
            .map(|r| r.route.clone())
            .unwrap_or_else(|| if local { ROUTES[0] } else { "cloud" }.to_string());

        let mut text = match request.goal.as_deref().map(str::trim) {
            Some(goal) if !goal.is_empty() && goal != task => {
                format!("{task}\n\nGoal (the task is done when this holds): {goal}")
            }
            _ => task.clone(),
        };
        if !local && self.config.redact_cloud {
            text = routing::redact_secrets(&text);
        }

        let prepared = {
            let conversation = conversation.clone();
            let runtime = self.runtime.clone();
            let model = model.clone();
            let entry = json!({"task": task, "goal": request.goal, "route": route,
                               "model": model.to_string()});
            blocking(move || {
                conversation.set_model(model);
                runtime.attach(&conversation, AttachOptions::default());
                let _ = conversation.append_custom_entry(TASK_ENTRY, Some(entry));
                conversation.prompt(&text, Vec::new())
            })
            .await
        };
        let rx = match prepared {
            Ok(rx) => rx,
            Err(e) => {
                if !persistent {
                    conversation.shutdown();
                }
                return Err((StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")));
            }
        };
        emit(json!({"type": "status", "node": "generate", "route": route,
                    "model": model.to_string()}));

        let mut last: Option<qt_core::message::AssistantMessage> = None;
        let mut connected = true;
        while let Ok(event) = rx.recv().await {
            let frame = match &event {
                AgentEvent::Stream(StreamEvent::TextDelta { delta, .. }) => {
                    Some(json!({"type": "token", "content": delta}))
                }
                AgentEvent::Stream(StreamEvent::ThinkingDelta { delta, .. }) => {
                    Some(json!({"type": "thinking", "content": delta}))
                }
                AgentEvent::ToolStart(tool) => Some(json!({"type": "tool", "phase": "start",
                    "id": tool.id, "name": tool.name, "args": tool.args})),
                AgentEvent::MessageEnd(Message::ToolResult(result)) => Some(json!({
                    "type": "tool", "phase": "end", "id": result.tool_call_id,
                    "name": result.tool_name, "is_error": result.is_error,
                    "output": truncate(&result.text(), TOOL_OUTPUT_LIMIT)})),
                AgentEvent::MessageEnd(Message::Assistant(message)) => {
                    self.record_usage(message);
                    last = Some(message.clone());
                    Some(
                        json!({"type": "usage", "model": format!("{}/{}", message.provider, message.model),
                        "input_tokens": message.usage.input_tokens,
                        "output_tokens": message.usage.output_tokens,
                        "cost_usd": message.usage.total_cost_usd}),
                    )
                }
                AgentEvent::RetryStart { attempt, error, .. } => Some(
                    json!({"type": "status", "node": "retry", "attempt": attempt, "error": error}),
                ),
                AgentEvent::CompactionStart { .. } => {
                    Some(json!({"type": "status", "node": "compact"}))
                }
                AgentEvent::Warning(warning) => {
                    Some(json!({"type": "status", "node": "warning", "message": warning}))
                }
                _ => None,
            };
            if let Some(frame) = frame
                && connected
                && !emit(frame)
            {
                connected = false;
                conversation.abort();
            }
        }
        if !persistent {
            conversation.shutdown();
        }
        let session_id = persistent.then(|| conversation.session_id());
        let (final_response, error) = match last {
            Some(m) if matches!(m.stop_reason, StopReason::Error | StopReason::Aborted) => (
                String::new(),
                Some(
                    m.error_message
                        .unwrap_or_else(|| "Request was aborted".into()),
                ),
            ),
            Some(m) => (m.text(), None),
            None => (String::new(), Some("no response".into())),
        };
        Ok(Outcome {
            route,
            model: model.to_string(),
            final_response,
            session_id,
            error,
        })
    }

    /// `POST /run`.
    pub async fn run(&self, request: TaskRequest) -> Response<Body> {
        let session_id = request.session_id.clone();
        match self.execute(request, &mut |_| true).await {
            Ok(outcome) if outcome.error.is_none() => http::json(
                StatusCode::OK,
                &json!({
                    "status": "success",
                    "final_response": outcome.final_response,
                    "hermes_brief": Value::Null,
                    "verification_results": Value::Null,
                    "session_id": session_id,
                    "route": outcome.route,
                    "model": outcome.model,
                }),
            ),
            Ok(outcome) => http::detail(
                StatusCode::INTERNAL_SERVER_ERROR,
                outcome.error.unwrap_or_default(),
            ),
            Err((status, message)) => http::detail(status, message),
        }
    }
}

/// `POST /stream`: SSE events while the task runs in a background task.
pub fn stream(agent: std::sync::Arc<Agent>, request: TaskRequest) -> Response<Body> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    tokio::spawn(async move {
        let sender = tx.clone();
        let mut emit = move |value: Value| sender.send(sse(&value)).is_ok();
        let session_id = request.session_id.clone();
        let result = agent.execute(request, &mut emit).await;
        let last = match result {
            Ok(outcome) => match outcome.error {
                None => json!({"type": "done", "route": outcome.route, "session_id": session_id,
                               "model": outcome.model}),
                Some(error) => json!({"type": "error", "message": error}),
            },
            Err((_, message)) => json!({"type": "error", "message": message}),
        };
        let _ = tx.send(sse(&last));
    });
    let body = futures::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|bytes| (Ok::<_, std::io::Error>(Frame::data(bytes)), rx))
    });
    let mut response = Response::new(http::stream(body));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        header::HeaderValue::from_static("no"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_cannot_be_paths() {
        assert!(valid_session_id("26ed7a27-251d-4ecf-8eaa-c7f80e7fc43c"));
        for bad in ["", "../x", "/etc/passwd", "a b", "a.jsonl"] {
            assert!(!valid_session_id(bad), "{bad}");
        }
    }

    #[test]
    fn truncates_on_char_boundaries() {
        assert_eq!(truncate("héllo", 2), "h…");
        assert_eq!(truncate("abc", 5), "abc");
    }
}
