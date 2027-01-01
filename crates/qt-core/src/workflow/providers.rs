//! Workflow contracts for model endpoints with known request and output semantics.

pub mod image_png;
mod openrouter;
mod plex;
mod prompt;
pub mod supra;
pub mod turnaround;

use std::collections::BTreeMap;
use std::future::Future;

use anyhow::{Result, anyhow};
use tokio_util::sync::CancellationToken;

use super::{Count, InputPort, Operation, OperationSchema, OutputPort, ValueSpec};

pub use openrouter::{ImageCatalogEntry, OpenRouterImages};
pub use plex::PlexModels;
pub use prompt::PROMPT_WRITER;
pub(crate) use prompt::{dispatch_prompt, prompt_choice};

#[derive(Debug, Clone, PartialEq)]
pub struct ModelChoice {
    pub label: String,
    pub operation: Operation,
    pub schema: OperationSchema,
}

#[derive(Debug, Default)]
pub struct ModelCatalog {
    pub choices: Vec<ModelChoice>,
    pub incomplete: Vec<IncompleteModel>,
}

#[derive(Debug)]
pub struct IncompleteModel {
    pub label: String,
    pub reason: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl IncompleteModel {
    fn new(label: String, reason: String, capabilities: &serde_json::Value) -> Self {
        let modalities = |key: &str| {
            capabilities[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().or_else(|| value["type"].as_str()))
                .filter(|name| !name.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };
        Self {
            label,
            reason,
            inputs: modalities("input_modalities"),
            outputs: modalities("output_modalities"),
        }
    }
}

impl ModelCatalog {
    fn sort(&mut self) {
        self.choices.sort_by(|a, b| a.label.cmp(&b.label));
        self.incomplete.sort_by(|a, b| a.label.cmp(&b.label));
    }
}

fn schema(revision: impl Into<String>) -> OperationSchema {
    OperationSchema {
        revision: revision.into(),
        inputs: BTreeMap::new(),
        outputs: BTreeMap::new(),
        parameters: BTreeMap::new(),
    }
}

fn value(kind: &str, formats: &[&str]) -> ValueSpec {
    ValueSpec {
        kind: kind.into(),
        formats: formats.iter().map(|mime| (*mime).into()).collect(),
        metadata: Default::default(),
        items: None,
    }
}

fn input(label: &str, value: ValueSpec, sources: Count) -> InputPort {
    InputPort {
        label: label.into(),
        value,
        sources,
    }
}

fn output(label: &str, value: ValueSpec) -> OutputPort {
    OutputPort {
        label: label.into(),
        value,
    }
}

async fn cancellable<T>(
    cancel: &CancellationToken,
    request: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(anyhow!("Model request cancelled")),
        result = request => result,
    }
}

#[cfg(test)]
mod tests;
