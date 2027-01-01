//! Tool-free prompt composition with one explicitly assembled request.

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;

use super::{ModelChoice, input, output, schema, value};
use crate::{
    catalog::ModelSpec,
    message::{ContentBlock, Message, StopReason, UserContent},
    provider::{self, ProviderConfig, ProviderKind, Request},
    workflow::{
        Count, NodeInvocation, NodeJobError, NodeReceipt, Operation, Parameter,
        ParameterConstraint, WorkflowStore, WorkflowValue,
    },
};

pub const PROMPT_WRITER: &str = "compose-prompt";
const INSTRUCTIONS: &str = "Compose one production-ready prompt for the downstream model. Use the supplied context as reference material. Return the prompt text only.";

pub(crate) fn prompt_choice(provider: &ProviderConfig, spec: &ModelSpec) -> Option<ModelChoice> {
    if spec.image_generation || !spec.input.iter().any(|modality| modality == "text") {
        return None;
    }
    let kind = if spec.api.is_empty() {
        provider.kind
    } else {
        ProviderKind::from_api(&spec.api)?
    };
    let mut schema = schema(format!("workflow-prompt-v1-{}", kind.api_name()));
    for (port, label, sources) in [
        ("prompt", "Prompt request", Count::ONE),
        ("brief", "Asset brief", Count::OPTIONAL),
        ("style", "Style guide", Count::OPTIONAL),
    ] {
        schema.inputs.insert(
            port.into(),
            input(label, value("text", &["text/plain"]), sources),
        );
    }
    if spec.supports_images() {
        schema.inputs.insert(
            "reference".into(),
            input(
                "Reference image",
                value("image", &["image/png", "image/jpeg", "image/webp"]),
                Count::OPTIONAL,
            ),
        );
    }
    schema.outputs.insert(
        "text".into(),
        output("Composed prompt", value("text", &["text/plain"])),
    );
    schema.parameters.insert(
        "instructions".into(),
        Parameter {
            label: "Writer instructions".into(),
            default: INSTRUCTIONS.into(),
            constraint: ParameterConstraint::Text,
        },
    );
    let max = if spec.max_tokens == 0 {
        4096
    } else {
        spec.max_tokens.min(4096)
    };
    schema.parameters.insert(
        "max_tokens".into(),
        Parameter {
            label: "Output tokens".into(),
            default: json!(max.min(1024)),
            constraint: ParameterConstraint::Number {
                min: 1.0,
                max: max as f64,
                integer: true,
            },
        },
    );
    Some(ModelChoice {
        label: format!("{} · {}", spec.display_name(), provider.label),
        operation: Operation::Model {
            connection: provider.id.clone(),
            model: spec.id.clone(),
            operation: PROMPT_WRITER.into(),
        },
        schema,
    })
}

pub(crate) async fn dispatch_prompt(
    http: &reqwest::Client,
    provider: &ProviderConfig,
    spec: ModelSpec,
    store: &WorkflowStore,
    call: NodeInvocation,
) -> Result<NodeReceipt> {
    let current = prompt_choice(provider, &spec).context("Model cannot compose text prompts")?;
    ensure!(
        current.operation == call.operation && current.schema == call.schema,
        "Prompt writer capabilities changed. Reload the model and review its ports."
    );
    let instructions = call
        .parameters
        .get("instructions")
        .and_then(|value| value.as_str())
        .filter(|text| !text.trim().is_empty())
        .context("Writer instructions are required")?;
    let max = call
        .parameters
        .get("max_tokens")
        .filter(|value| current.schema.parameters["max_tokens"].accepts(value))
        .and_then(|value| value.as_f64())
        .context("Invalid prompt writer token limit")? as u32;
    let mut blocks = Vec::new();
    for (port, label) in [
        ("prompt", "Prompt request"),
        ("brief", "Asset brief"),
        ("style", "Style guide"),
    ] {
        match call.inputs.get(port).map(Vec::as_slice) {
            Some([WorkflowValue::Text { text }]) if port != "prompt" || !text.trim().is_empty() => {
                blocks.push(ContentBlock::text(format!("{label}\n{text}")));
            }
            None if port != "prompt" => {}
            _ => anyhow::bail!("Expected text on prompt writer input {port}"),
        }
    }
    if let Some(reference) = call.inputs.get("reference") {
        ensure!(
            spec.supports_images(),
            "The selected prompt writer does not accept images"
        );
        let [WorkflowValue::Artifact { asset, format, .. }] = reference.as_slice() else {
            anyhow::bail!("Expected one prompt writer reference image");
        };
        ensure!(
            matches!(format.as_str(), "image/png" | "image/jpeg" | "image/webp"),
            "Unsupported prompt writer reference image type"
        );
        ensure!(
            asset.len() <= 12 * 1024 * 1024,
            "Prompt writer reference exceeds 12 MiB"
        );
        let (asset, store) = (asset.clone(), store.clone());
        let data = tokio::task::spawn_blocking(move || -> Result<String> {
            let mut bytes = Vec::new();
            store.copy_asset(&asset, &mut bytes)?;
            Ok(STANDARD.encode(bytes))
        })
        .await??;
        blocks.push(ContentBlock::text("Reference image"));
        blocks.push(ContentBlock::Image {
            data,
            mime_type: format.clone(),
        });
    }
    ensure!(!call.cancel.is_cancelled(), "Prompt writer cancelled");
    let request = Request {
        model: spec.id.clone(),
        model_spec: Some(spec),
        system: instructions.into(),
        messages: vec![Message::User {
            content: UserContent::Blocks(blocks),
            timestamp: None,
        }],
        max_tokens: max,
        ..Default::default()
    };
    let result = provider::stream(http, provider, &request, &call.cancel, &mut |_| {}).await;
    let failure = match result.stop_reason {
        StopReason::Error => Some(
            result
                .error_message
                .clone()
                .unwrap_or_else(|| "Prompt writer provider request failed".into()),
        ),
        StopReason::Aborted => Some("Prompt writer cancelled".into()),
        StopReason::Length => Some("Prompt writer reached its output token limit".into()),
        StopReason::ToolCall => Some("Prompt writer returned an unexpected tool call".into()),
        StopReason::Stop => None,
    };
    if let Some(message) = failure {
        return Err(match result.response_id {
            Some(job_id) => NodeJobError { job_id, message }.into(),
            None => anyhow::anyhow!(message),
        });
    }
    let text = result.text();
    ensure!(!text.trim().is_empty(), "Prompt writer returned no text");
    Ok(NodeReceipt {
        outputs: [("text".into(), WorkflowValue::Text { text })].into(),
        job_id: result.response_id,
    })
}
