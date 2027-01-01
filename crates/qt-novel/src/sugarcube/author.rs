//! Typed, source-preserving edits. Only the compiler can create a field and
//! its token ranges. The caller supplies values, never replacement syntax.
use super::*;
use sha2::{Digest, Sha256};
use std::{ops::Range, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateValue {
    Flag(bool),
    Counter(i32),
    Requires(String),
    Forbids(String),
    Compare(String, Comparison, i32),
    Minimum(String, i32),
}

#[derive(Debug)]
pub struct StateField {
    pub label: String,
    pub line: usize,
    pub value: StateValue,
    token: Range<usize>,
    threshold: Option<Range<usize>>,
}

fn span(body: &str, token: &str) -> Result<Range<usize>> {
    let offset = (token.as_ptr() as usize)
        .checked_sub(body.as_ptr() as usize)
        .context("Invalid state token")?;
    let range = offset..offset + token.len();
    ensure!(body.get(range.clone()) == Some(token), "Invalid state span");
    Ok(range)
}

impl StateField {
    pub(super) fn assignment(
        body: &str,
        statement: &str,
        effect: &Effect,
        choice: Option<&str>,
    ) -> Result<Self> {
        let token = span(
            body,
            statement
                .split_whitespace()
                .next_back()
                .context("Missing value")?,
        )?;
        let (name, operation, value) = match effect {
            Effect::Set(name, Scalar::Flag(v)) => (name, "Set", StateValue::Flag(*v)),
            Effect::Set(name, Scalar::Counter(v)) => (name, "Set", StateValue::Counter(*v)),
            Effect::Add(name, v) => (name, "Add to", StateValue::Counter(*v)),
            Effect::Set(_, Scalar::Inventory(_)) | Effect::Acquire(..) | Effect::Remove(..) => {
                anyhow::bail!("Inventory edits require source review")
            }
        };
        let label = match choice {
            Some(label) => format!("On “{label}” · {operation} ${name}"),
            None => format!("Initial ${name}"),
        };
        Ok(Self {
            label,
            line: 0,
            value,
            token,
            threshold: None,
        })
    }

    pub(super) fn condition(
        body: &str,
        label: &str,
        var: &str,
        literal: Option<&str>,
        value: StateValue,
    ) -> Result<Self> {
        Ok(Self {
            label: label.into(),
            line: 0,
            value,
            token: span(body, var)?,
            threshold: literal.map(|n| span(body, n)).transpose()?,
        })
    }
}

#[derive(Debug)]
pub struct StateForm {
    passage: String,
    revision: [u8; 32],
    disk_revision: [u8; 32],
    fields: Vec<StateField>,
    flags: Vec<String>,
    counters: Vec<String>,
}

impl TwineSource {
    pub fn state_form(&self, name: &str, edits: &BTreeMap<String, String>) -> Result<StateForm> {
        let draft = self.edited_twee(edits)?;
        let story = draft.sugarcube()?;
        let passage = draft
            .passages()
            .iter()
            .find(|p| p.name == name)
            .context("Unknown passage")?;
        let mut fields = parser::state_fields(passage, &story)?;
        let mut previous = 0;
        let mut line = 1;
        for field in &mut fields {
            line += passage.body[previous..field.token.start]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            field.line = line;
            previous = field.token.start;
        }
        let mut flags = Vec::new();
        let mut counters = Vec::new();
        for (name, value) in story.initial {
            match value {
                Scalar::Flag(_) => flags.push(name),
                Scalar::Counter(_) => counters.push(name),
                Scalar::Inventory(_) => (),
            }
        }
        Ok(StateForm {
            passage: name.to_owned(),
            revision: Sha256::digest(draft.original().as_bytes()).into(),
            disk_revision: self.disk_revision,
            fields,
            flags,
            counters,
        })
    }
}

impl StateForm {
    pub fn fields(&self) -> &[StateField] {
        &self.fields
    }
    pub fn flags(&self) -> &[String] {
        &self.flags
    }
    pub fn counters(&self) -> &[String] {
        &self.counters
    }

    pub fn apply(
        &self,
        source: &TwineSource,
        path: &Path,
        edits: &BTreeMap<String, String>,
        values: &[StateValue],
    ) -> Result<BTreeMap<String, String>> {
        ensure!(values.len() == self.fields.len(), "Incomplete state edit");
        let draft = source.edited_twee(edits)?;
        ensure!(
            source.disk_revision == self.disk_revision
                && Sha256::digest(draft.original().as_bytes())[..] == self.revision,
            "Draft changed. Review state again."
        );
        let original = source
            .passages()
            .iter()
            .find(|p| p.name == self.passage)
            .context("Missing passage")?;
        let mut body = edits.get(&self.passage).unwrap_or(&original.body).clone();
        for (field, value) in self.fields.iter().zip(values).rev() {
            if &field.value == value {
                continue;
            }
            let replacement = match (&field.value, value) {
                (StateValue::Flag(_), StateValue::Flag(v)) => v.to_string(),
                (StateValue::Counter(_), StateValue::Counter(n)) => n.to_string(),
                (StateValue::Forbids(_), StateValue::Forbids(name))
                | (StateValue::Requires(_), StateValue::Requires(name))
                    if self.flags.contains(name) =>
                {
                    format!("${name}")
                }
                (StateValue::Compare(_, a, _), StateValue::Compare(_, b, _)) if a != b => {
                    anyhow::bail!("Changing the comparison operator requires a source edit")
                }
                (StateValue::Compare(old, _, previous), StateValue::Compare(name, _, n))
                | (StateValue::Minimum(old, previous), StateValue::Minimum(name, n))
                    if self.counters.contains(name) =>
                {
                    if n != previous {
                        body.replace_range(
                            field.threshold.clone().context("Missing threshold")?,
                            &n.to_string(),
                        );
                    }
                    if old == name {
                        continue;
                    }
                    format!("${name}")
                }
                _ => anyhow::bail!("Invalid state value at line {}", field.line),
            };
            body.replace_range(field.token.clone(), &replacement);
        }
        let mut next = edits.clone();
        if body == original.body {
            next.remove(&self.passage);
        } else {
            next.insert(self.passage.clone(), body);
        }
        source.edited_twee(&next)?;
        ensure!(
            source.matches_disk(path)?,
            "Source changed. Cancel and use Reimport changes."
        );
        Ok(next)
    }
}
