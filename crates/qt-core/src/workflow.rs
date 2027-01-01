//! Project workflow documents and provider-independent graph validation.

mod assets;
mod graph;
pub mod providers;
mod run;
mod schema;
mod store;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use assets::AssetRef;
pub use graph::{BindingIssue, ConnectError, LinkState, PlanIssue, RunPlan};
pub use run::{
    NodeInputs, NodeInvocation, NodeJobError, NodeOutputs, NodeReceipt, NodeRun, RunControl,
    RunManifest, RunRequest, RunStatus, WorkflowValue,
};
pub use schema::{
    Count, InputPort, Mismatch, OperationSchema, OutputPort, Parameter, ParameterConstraint,
    ValueSpec,
};

pub use store::{
    SavedPromptTemplate, SavedWorkflow, WorkflowConflict, WorkflowRevision, WorkflowStore,
};

pub type NodeId = String;
pub type PortId = String;

const DOCUMENT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    version: u32,
    pub title: String,
    #[serde(default)]
    pub nodes: BTreeMap<NodeId, Node>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub positions: BTreeMap<NodeId, Position>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub title: String,
    pub operation: Operation,
    pub schema: OperationSchema,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_settings: Vec<OperationSettings>,
    /// Absent means the input takes ordinary links.
    #[serde(default)]
    pub prompts: BTreeMap<PortId, Prompt>,
    /// Project-retained files or text emitted by an input node.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub input_values: NodeOutputs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationSettings {
    pub operation: Operation,
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug)]
pub struct OperationChange {
    /// Commit by replacing the current document in a single undoable edit.
    pub document: Workflow,
    pub links: Vec<LinkChange>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct LinkChange {
    pub link: Link,
    pub before: LinkState,
    pub after: LinkState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Operation {
    Input,
    Template,
    Adapter {
        adapter: String,
        operation: String,
    },
    Model {
        /// Profile identifier only. Credentials are resolved at execution.
        connection: String,
        model: String,
        operation: String,
    },
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Prompt {
    Literal {
        text: String,
    },
    Template {
        template: String,
        revision: String,
        body: String,
        #[serde(default)]
        tokens: BTreeMap<String, TextBinding>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum TextBinding {
    Literal { text: String },
    Output { endpoint: Endpoint },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Endpoint {
    pub node: NodeId,
    pub port: PortId,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Link {
    pub from: Endpoint,
    pub to: Endpoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

impl Workflow {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            version: DOCUMENT_VERSION,
            title: title.into(),
            nodes: BTreeMap::new(),
            links: Vec::new(),
            positions: BTreeMap::new(),
        }
    }

    pub fn from_json(bytes: &[u8]) -> anyhow::Result<Self> {
        let doc: Self = serde_json::from_slice(bytes)?;
        doc.validate_document()?;
        Ok(doc)
    }

    pub fn to_json(&self) -> anyhow::Result<Value> {
        self.validate_document()?;
        Ok(serde_json::to_value(self)?)
    }

    /// Preview a model, operation or schema revision change without altering
    /// the current document. Model-specific settings are restored only if
    /// they satisfy the newly resolved schema.
    pub fn preview_operation(
        &self,
        id: &str,
        operation: Operation,
        schema: OperationSchema,
    ) -> anyhow::Result<OperationChange> {
        let mut document = self.clone();
        let node = document
            .nodes
            .get_mut(id)
            .ok_or_else(|| PlanIssue::UnknownNode(id.into()))?;
        let previous = node
            .previous_settings
            .iter()
            .position(|settings| settings.operation == node.operation)
            .unwrap_or_else(|| {
                node.previous_settings.push(OperationSettings {
                    operation: node.operation.clone(),
                    parameters: BTreeMap::new(),
                });
                node.previous_settings.len() - 1
            });
        node.previous_settings[previous]
            .parameters
            .extend(std::mem::take(&mut node.parameters));
        if let Some(settings) = node
            .previous_settings
            .iter()
            .find(|settings| settings.operation == operation)
        {
            node.parameters = settings
                .parameters
                .iter()
                .filter(|(name, value)| {
                    schema
                        .parameters
                        .get(*name)
                        .is_some_and(|spec| spec.accepts(value))
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
        }
        node.operation = operation;
        node.schema = schema;
        document.validate_document()?;
        let links = self
            .links
            .iter()
            .zip(self.link_states().into_iter().zip(document.link_states()))
            .filter(|(_, (before, after))| before != after)
            .map(|(link, (before, after))| LinkChange {
                link: link.clone(),
                before,
                after,
            })
            .collect();
        Ok(OperationChange { document, links })
    }

    // Repairable graph problems are allowed on disk. Structural issues that
    // make a port, position, or edge ambiguous are rejected on both paths.
    fn validate_document(&self) -> anyhow::Result<()> {
        use anyhow::ensure;

        ensure!(
            self.version == DOCUMENT_VERSION,
            "Unsupported workflow document version {}",
            self.version
        );
        for (id, node) in &self.nodes {
            ensure!(!id.trim().is_empty(), "Workflow node ID is empty");
            let schema = &node.schema;
            ensure!(
                !schema.revision.trim().is_empty(),
                "Node {id} has no schema revision"
            );
            for (port, input) in &schema.inputs {
                ensure!(
                    !port.trim().is_empty()
                        && input.value.valid()
                        && input.sources.valid()
                        && input.sources.max != Some(0),
                    "Invalid input schema for {id}/{port}"
                );
            }
            for (port, output) in &schema.outputs {
                ensure!(
                    !port.trim().is_empty() && output.value.valid(),
                    "Invalid output schema for {id}/{port}"
                );
            }
            for (name, parameter) in &schema.parameters {
                ensure!(
                    !name.trim().is_empty() && parameter.accepts(&parameter.default),
                    "Invalid default for {id}/{name}"
                );
            }
        }
        for (id, position) in &self.positions {
            ensure!(
                self.nodes.contains_key(id) && position.x.is_finite() && position.y.is_finite(),
                "Invalid position for node {id}"
            );
        }
        let mut seen = std::collections::BTreeSet::new();
        for link in &self.links {
            ensure!(seen.insert(link), "Duplicate workflow link");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
