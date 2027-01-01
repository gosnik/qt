//! The resolved contract of one model operation or built-in node.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::PortId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueSpec {
    /// Semantic type, such as `image`, `calibrated_views`, or `aligned_materials`.
    pub kind: String,
    /// An empty set means the producer makes no format guarantee or the
    /// consumer accepts all formats of this kind.
    #[serde(default)]
    pub formats: BTreeSet<String>,
    #[serde(default)]
    pub metadata: BTreeSet<String>,
    /// Bounds on the item count within a structured value, independent of
    /// how many separate links can bind the input port.
    #[serde(default)]
    pub items: Option<Count>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub min: u32,
    pub max: Option<u32>,
}

impl Count {
    pub const ONE: Self = Self {
        min: 1,
        max: Some(1),
    };

    pub const OPTIONAL: Self = Self {
        min: 0,
        max: Some(1),
    };

    pub(crate) fn valid(self) -> bool {
        self.max.is_none_or(|max| max >= self.min)
    }

    pub(crate) fn contains(self, offered: Self) -> bool {
        offered.min >= self.min
            && self
                .max
                .is_none_or(|limit| offered.max.is_some_and(|max| max <= limit))
    }
}

impl ValueSpec {
    pub fn accepts(&self, offered: &Self) -> Result<(), Mismatch> {
        if offered.kind != self.kind {
            return Err(Mismatch::Kind {
                expected: self.kind.clone(),
                offered: offered.kind.clone(),
            });
        }
        if !self.formats.is_empty()
            && (offered.formats.is_empty() || !offered.formats.is_subset(&self.formats))
        {
            return Err(Mismatch::Format);
        }
        let missing = self
            .metadata
            .difference(&offered.metadata)
            .cloned()
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(Mismatch::Metadata(missing));
        }
        if let Some(items) = self.items
            && !offered.items.is_some_and(|count| items.contains(count))
        {
            return Err(Mismatch::Items);
        }
        Ok(())
    }

    pub(crate) fn valid(&self) -> bool {
        !self.kind.trim().is_empty() && self.items.is_none_or(Count::valid)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Mismatch {
    #[error("expected {expected}, got {offered}")]
    Kind { expected: String, offered: String },
    #[error("the output does not guarantee a supported format")]
    Format,
    #[error("required metadata is missing: {0:?}")]
    Metadata(Vec<String>),
    #[error("the output does not guarantee the required item count")]
    Items,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputPort {
    pub label: String,
    pub value: ValueSpec,
    /// Bindings are collected in document link order.
    pub sources: Count,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputPort {
    pub label: String,
    pub value: ValueSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationSchema {
    /// Adapter/catalog revision or a local schema revision. Keep this
    /// snapshot with the document so opening it does not require a catalog.
    pub revision: String,
    #[serde(default)]
    pub inputs: BTreeMap<PortId, InputPort>,
    #[serde(default)]
    pub outputs: BTreeMap<PortId, OutputPort>,
    /// Adapter-defined properties, e.g. defaults, bounds or available choices.
    #[serde(default)]
    pub parameters: BTreeMap<String, Parameter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub label: String,
    pub default: Value,
    pub constraint: ParameterConstraint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParameterConstraint {
    Text,
    Toggle,
    Choice { values: Vec<String> },
    Number { min: f64, max: f64, integer: bool },
}

impl Parameter {
    pub fn accepts(&self, value: &Value) -> bool {
        match &self.constraint {
            ParameterConstraint::Text => value.is_string(),
            ParameterConstraint::Toggle => value.is_boolean(),
            ParameterConstraint::Choice { values } => value
                .as_str()
                .is_some_and(|value| values.iter().any(|choice| choice == value)),
            ParameterConstraint::Number { min, max, integer } => {
                value.as_f64().is_some_and(|value| {
                    (*min..=*max).contains(&value) && (!integer || value.fract() == 0.0)
                })
            }
        }
    }
}
