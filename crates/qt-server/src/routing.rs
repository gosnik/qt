//! ai-stack's task routing: a local model classifies each task into one of
//! [`ROUTES`], and secrets are redacted before a task leaves the machine.

use std::sync::OnceLock;

use qt_core::engine::Engine;
use qt_core::local_models::LocalModelsConfig;
use qt_core::message::{ContentBlock, Message, StopReason, UserContent};
use qt_core::provider::{ModelRef, Request, ThinkingLevel};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::config::ROUTES;

/// ai-stack `prompts/classify.md`.
pub const CLASSIFY_PROMPT: &str = r#"You classify software engineering tasks.

Return only JSON matching this schema:

{
  "route": "local_only | cheap_cloud | strong_cloud | reasoning_cloud",
  "confidence": 0.0,
  "reason": "brief reason",
  "required_context": ["files", "tests", "logs", "docs"],
  "suggested_files": []
}

Task:
{{task}}"#;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Routing {
    pub route: String,
    pub confidence: f64,
    pub reason: String,
    pub required_context: Vec<String>,
    pub suggested_files: Vec<String>,
}

impl Routing {
    pub fn local(reason: impl Into<String>) -> Self {
        Self {
            route: ROUTES[0].into(),
            confidence: 0.0,
            reason: reason.into(),
            required_context: Vec::new(),
            suggested_files: Vec::new(),
        }
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Parse the classifier's answer; anything unusable is `local_only`, as
/// in ai-stack.
pub fn parse_routing(text: &str) -> Routing {
    let trimmed = text.trim();
    let body = match (trimmed.find('{'), trimmed.rfind('}')) {
        (Some(start), Some(end)) if end > start => &trimmed[start..=end],
        _ => trimmed,
    };
    let value: Value = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(e) => return Routing::local(format!("Failed to parse model response: {e}")),
    };
    let route = value.get("route").and_then(Value::as_str).unwrap_or("");
    if !ROUTES.contains(&route) {
        return Routing::local(format!(
            "Failed to parse model response: unknown route '{route}'"
        ));
    }
    Routing {
        route: route.into(),
        confidence: value
            .get("confidence")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        reason: value
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .into(),
        required_context: strings(value.get("required_context")),
        suggested_files: strings(value.get("suggested_files")),
    }
}

/// Ask `model` to route `task`.
pub async fn classify(
    engine: &Engine,
    model: &ModelRef,
    task: &str,
    cancel: &CancellationToken,
) -> Routing {
    let Some(provider) = engine.provider(&model.provider) else {
        return Routing::local(format!("Unknown classifier provider '{}'", model.provider));
    };
    let request = Request {
        model: model.id.clone(),
        messages: vec![Message::user_text(
            CLASSIFY_PROMPT.replace("{{task}}", task),
        )],
        max_tokens: 1024,
        thinking: ThinkingLevel::Off,
        ..Request::default()
    };
    let message =
        qt_core::provider::stream(engine.http(), &provider, &request, cancel, &mut |_| {}).await;
    if matches!(message.stop_reason, StopReason::Error | StopReason::Aborted) {
        return Routing::local(format!(
            "Classifier failed: {}",
            message.error_message.unwrap_or_else(|| "aborted".into())
        ));
    }
    parse_routing(&message.text())
}

fn secret_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let mut patterns: Vec<Regex> = ["api[-_]?key", "auth[-_]?token", "secret", "password"]
            .iter()
            .filter_map(|p| Regex::new(&format!(r"(?i)({p})\s*[:=]\s*[^\s,]+")).ok())
            .collect();
        patterns.extend(Regex::new(r"sk-[a-zA-Z0-9\-_]{20,}").ok());
        patterns
    })
}

/// ai-stack's `redact_secrets`: `key=value` pairs for key-like names and
/// `sk-` tokens become `***REDACTED***`.
pub fn redact_secrets(text: &str) -> String {
    secret_patterns()
        .iter()
        .fold(text.to_string(), |acc, pattern| {
            pattern.replace_all(&acc, "***REDACTED***").into_owned()
        })
}

fn redact_arguments(value: &mut Value) {
    match value {
        Value::String(text) => *text = redact_secrets(text),
        Value::Array(items) => items.iter_mut().for_each(redact_arguments),
        Value::Object(fields) => {
            for (key, value) in fields {
                if value.is_string()
                    && secret_patterns()
                        .iter()
                        .any(|p| p.is_match(&format!("{key}=value")))
                {
                    *value = Value::String("***REDACTED***".into());
                } else {
                    redact_arguments(value);
                }
            }
        }
        _ => {}
    }
}

/// Scrub outgoing text, preserving call identifiers, signed reasoning,
/// binary media and the shape of structured arguments.
pub(crate) fn redact_request(request: &mut Request) {
    request.system = redact_secrets(&request.system);
    for message in &mut request.messages {
        let blocks = match message {
            Message::User {
                content: UserContent::Text(text),
                ..
            } => {
                *text = redact_secrets(text);
                continue;
            }
            Message::User {
                content: UserContent::Blocks(blocks),
                ..
            } => blocks,
            Message::Assistant(reply) => &mut reply.content,
            Message::ToolResult(result) => {
                // Provider adapters need the response blocks, never local
                // diagnostic details (which may contain the unabridged file).
                result.details = None;
                &mut result.content
            }
        };
        for block in blocks {
            match block {
                ContentBlock::Text { text } => *text = redact_secrets(text),
                ContentBlock::ToolCall { arguments, .. } => redact_arguments(arguments),
                _ => {}
            }
        }
    }
}

/// Resolve a configured or requested model: `provider/id`, or a bare id
/// of a local worker model or any known model.
pub fn resolve_model(
    engine: &Engine,
    local: &LocalModelsConfig,
    name: &str,
) -> Result<ModelRef, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("model must not be empty".into());
    }
    if local.find_model(name).is_some() {
        return Ok(ModelRef::new(qt_core::local_models::PROVIDER_ID, name));
    }
    if let Some(parsed) = ModelRef::parse(name)
        && engine.provider(&parsed.provider).is_some()
    {
        return Ok(parsed);
    }
    engine
        .known_models()
        .into_iter()
        .find(|m| m.id.eq_ignore_ascii_case(name))
        .map(|m| m.model_ref())
        .ok_or_else(|| format!("Unknown model '{name}'"))
}

/// Whether `model` runs on this machine (no data leaves it).
pub fn is_local(engine: &Engine, model: &ModelRef) -> bool {
    engine
        .provider(&model.provider)
        .is_some_and(|p| p.runs_locally(&p.model_spec(&model.id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classifier_answers() {
        let routing = parse_routing(
            "```json\n{\"route\": \"strong_cloud\", \"confidence\": 0.8, \"reason\": \"big\", \"required_context\": [\"files\"], \"suggested_files\": [\"a.rs\"]}\n```",
        );
        assert_eq!(routing.route, "strong_cloud");
        assert_eq!(routing.suggested_files, ["a.rs"]);
        assert_eq!(parse_routing("no json here").route, "local_only");
        let unknown = parse_routing(r#"{"route": "moon"}"#);
        assert_eq!(unknown.route, "local_only");
        assert!(unknown.reason.contains("moon"));
    }

    #[test]
    fn cloud_replay_preserves_tool_shape_without_revealing_nested_secrets() {
        let mut args = serde_json::json!({"params":[{"api_key":"private", "n": 4}, "password=private"],"path":"notes.txt"});
        redact_arguments(&mut args);
        assert_eq!(
            args,
            serde_json::json!({"params":[{"api_key":"***REDACTED***", "n":4}, "***REDACTED***"], "path":"notes.txt"})
        );
    }

    #[test]
    fn redacts_like_ai_stack() {
        assert_eq!(
            redact_secrets(
                "use API_KEY=abc123, then password: hunter2 and sk-abcdefghijklmnopqrstuvwx"
            ),
            "use ***REDACTED***, then ***REDACTED*** and ***REDACTED***"
        );
        assert_eq!(redact_secrets("no secrets here"), "no secrets here");
    }
}
