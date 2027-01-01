//! Keep structural operations separate from unsaved prose. Replay them on
//! incoming revisions only when the affected header still has its base value.
use super::source::{TwinePassage, TwineSource};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PassageEdit {
    Create {
        name: String,
        x: i32,
        y: i32,
    },
    Rename {
        from: String,
        to: String,
    },
    Start(String),
    Tags {
        name: String,
        tags: Vec<String>,
    },
    Position {
        name: String,
        x: i32,
        y: i32,
    },
    Connect {
        from: String,
        to: String,
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Step {
    pub(super) edit: PassageEdit,
    before: Value,
}

pub(super) fn safe(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.starts_with("::")
            && name.len() <= 256
            && name.trim() == name
            && !name.chars().any(char::is_control)
            && !name.contains(['[', ']', '{', '}', '|', '<', '>', '\\', '$', '"'])
            && !matches!(name, "StoryTitle" | "StoryData" | "StoryInit"),
        "Choose a short, non-reserved passage name without markup"
    );
    Ok(())
}
fn header(name: &str, tags: &[String], metadata: &Value) -> Result<String> {
    safe(name)?;
    ensure!(metadata.is_object(), "Expected a passage metadata object");
    let mut line = format!(":: {name}");
    if !tags.is_empty() {
        for tag in tags {
            ensure!(
                !tag.is_empty()
                    && tag.len() <= 128
                    && !tag.chars().any(char::is_whitespace)
                    && !tag.contains(['[', ']', '\\']),
                "Invalid passage tag"
            );
        }
        line.push_str(&format!(" [{}]", tags.join(" ")));
    }
    if metadata != &json!({}) {
        line.push_str(&format!(" {metadata}"));
    }
    Ok(line)
}

impl TwineSource {
    pub fn structural_edits(&self) -> usize {
        self.steps.len()
    }

    fn named(&self, name: &str) -> Result<&TwinePassage> {
        self.passages()
            .iter()
            .find(|p| p.name == name)
            .with_context(|| format!("Missing passage {name}"))
    }

    fn prior(&self, action: &PassageEdit) -> Result<Value> {
        use PassageEdit::*;
        // Names alone cannot distinguish an external rename followed by
        // reuse of the old name. Require the original target body as evidence
        // for structural replay. Other passages can still merge independently.
        let (name, property) = match action {
            Tags { name, .. } => (name, json!(self.named(name)?.tags)),
            Position { name, .. } => (name, self.named(name)?.metadata["position"].clone()),
            Start(name) => (
                name,
                json!(self.metadata()["start"].as_str().unwrap_or("Start")),
            ),
            Rename { from, .. } => (from, json!(self.named(from)?.id)),
            _ => return Ok(Value::Null),
        };
        let passage = self.named(name)?;
        Ok(json!([
            property,
            format!("{:x}", Sha256::digest(passage.body.as_bytes()))
        ]))
    }

    pub(super) fn replay(&self, mut incoming: Self) -> Result<Self> {
        // A local structural step can refer to the identity from a previous
        // review. Restore these before checking its recorded preconditions.
        for p in &mut incoming.passages {
            if let Some(id) = self.external_ids.get(&p.name) {
                p.id.clone_from(id);
                incoming.external_ids.insert(p.name.clone(), id.clone());
            }
        }
        for step in &self.steps {
            ensure!(
                incoming.prior(&step.edit)? == step.before,
                "A passage affected by map edits changed externally. Resolve its identity and properties before reimport."
            );
            // A tag change may be paired with a body edit that makes the
            // resulting passage valid. The merged draft is validated at resolve.
            incoming = incoming
                .apply_step_checked(step, !matches!(step.edit, PassageEdit::Tags { .. }))?;
        }
        Ok(incoming)
    }

    pub fn arrange(
        &self,
        edits: &BTreeMap<String, String>,
        action: PassageEdit,
    ) -> Result<(Self, BTreeMap<String, String>)> {
        use PassageEdit::*;
        let edited = if matches!(action, Tags { .. }) {
            // A tag change and its body edits may only be valid together.
            // apply_step validates the resulting combined story below.
            self.draft_twee(edits)?
        } else {
            self.edited_twee(edits)?
        };
        if let Connect { from, to, label } = action {
            ensure!(
                from != "StoryInit" && to != "StoryInit",
                "Select playable passages"
            );
            let p = edited.named(&from)?;
            let target = edited.named(&to)?;
            ensure!(
                p.is_playable_for(self.format()) && target.is_playable_for(self.format()),
                "Select playable passages"
            );
            if self.format() == crate::TwineFormat::Harlowe339 {
                ensure!(
                    !target.is_script()
                        && !target.is_stylesheet()
                        && !p.is_script()
                        && !p.is_stylesheet()
                        && super::harlowe::literal(&to),
                    "Use a plain Harlowe destination for Connect, or edit the source directly."
                );
            }
            ensure!(
                !label.trim().is_empty()
                    && label.trim() == label
                    && label.len() <= 512
                    && !label.chars().any(char::is_control)
                    && !label.contains(['[', ']', '<', '>', '|', '"', '$', '\\']),
                "Choose a plain choice label"
            );
            safe(&to)?;
            let mut merged = edits.clone();
            let newline = if self.original().contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let mut text = p.body.clone();
            if !text.is_empty() {
                text.push_str(newline);
            }
            text.push_str(&format!("[[{label}->{to}]]"));
            merged.insert(from, text);
            let source = self.edited_twee(&BTreeMap::new())?;
            let connected = source.edited_twee(&merged)?;
            if self.format() == crate::TwineFormat::Harlowe339 {
                ensure!(
                    connected
                        .harlowe_references()?
                        .iter()
                        .any(|r| r.passage == p.name
                            && r.span.start >= p.body.len()
                            && r.target.as_deref() == Some(to.as_str())),
                    "Cannot verify the appended link. Edit the passage source directly."
                );
            }
            return Ok((source, merged));
        }
        ensure!(
            self.steps.len() < 128,
            "Export and reopen before making more map changes"
        );
        let step = Step {
            before: self.prior(&action)?,
            edit: action,
        };
        let original = self.apply_step_checked(&step, !matches!(step.edit, Tags { .. }))?;
        let changed = edited.apply_step(&step)?;
        let mut retained = BTreeMap::new();
        for p in changed.passages() {
            if original.named(&p.name)?.body != p.body {
                retained.insert(p.name.clone(), p.body.clone());
            }
        }
        Ok((original, retained))
    }

    fn apply_step(&self, step: &Step) -> Result<Self> {
        self.apply_step_checked(step, true)
    }

    fn apply_step_checked(&self, step: &Step, validate: bool) -> Result<Self> {
        use PassageEdit::*;
        if self.story_range.is_none() {
            return self
                .edited_twee(&BTreeMap::new())?
                .apply_step_checked(step, validate);
        }
        let mut patches = Vec::<(Range<usize>, String)>::new();
        let mut start = None;
        let mut renamed = None;
        let mut text = self.original().to_owned();
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        match &step.edit {
            Create { name, x, y } => {
                ensure!(self.passages.len() < 512, "Too many passages");
                let line = header(
                    name,
                    &[],
                    &json!({"position":format!("{x},{y}"),"size":"100,100"}),
                )?;
                text.push_str(&format!("{newline}{newline}{line}{newline}"));
            }
            Start(name) => {
                ensure!(name != "StoryInit", "Choose a playable start");
                ensure!(
                    self.named(name)?.is_playable_for(self.format()),
                    "Choose a playable start"
                );
                start = Some(name);
            }
            Rename { from, to } => {
                let story = super::harlowe::Targets::new(self)?;
                ensure!(
                    !self.named(from)?.is_initialization_for(self.format()) && from != to,
                    "Choose a different playable passage name"
                );
                let passage = self.named(from)?;
                patches.push((
                    passage.header_range.clone().context("Missing header")?,
                    header(to, &passage.tags, &passage.metadata)?,
                ));
                if self.metadata()["start"].as_str().unwrap_or("Start") == from {
                    start = Some(to);
                }
                renamed = Some((from, to));
                let renames = BTreeMap::from([(from.clone(), to.clone())]);
                for p in self.passages() {
                    let body = story.retarget(&p.name, &p.body, &renames)?;
                    if body != p.body {
                        patches.push((p.body_range.clone().context("Missing body")?, body));
                    }
                }
            }
            Position { name, .. } | Tags { name, .. } => {
                let p = self.named(name)?;
                let mut meta = p.metadata.clone();
                let mut tags = &p.tags;
                if let Position { x, y, .. } = &step.edit {
                    meta.as_object_mut()
                        .context("Invalid passage metadata")?
                        .insert("position".into(), json!(format!("{x},{y}")));
                }
                if let Tags { tags: new, .. } = &step.edit {
                    tags = new;
                }
                patches.push((
                    p.header_range.clone().context("Missing header")?,
                    header(name, tags, &meta)?,
                ));
            }
            Connect { .. } => anyhow::bail!("Connection belongs to passage source"),
        }
        if let Some(name) = start {
            let mut metadata = self.metadata().clone();
            metadata["start"] = json!(name);
            patches.push((
                self.story_range.clone().context("Missing story data")?,
                serde_json::to_string_pretty(&metadata)?.replace('\n', newline),
            ));
        }
        patches.sort_by_key(|(range, _)| range.start);
        for (range, value) in patches.into_iter().rev() {
            text.replace_range(range, &value);
        }
        let mut next = Self::parse(&text)?;
        let mut ids = std::collections::BTreeSet::new();
        for p in &mut next.passages {
            let old_name = renamed
                .filter(|(_, to)| *to == &p.name)
                .map_or(&p.name, |(from, _)| from);
            if let Ok(old) = self.named(old_name) {
                p.part = old.part;
                p.id.clone_from(&old.id);
            }
            ensure!(
                ids.insert(&p.id),
                "That name belongs to a renamed passage. Choose another name."
            );
        }
        if validate {
            next.validate_dialect()?;
        }
        next.parts.clone_from(&self.parts);
        next.disk_revision = self.disk_revision;
        next.external_ids.clone_from(&self.external_ids);
        next.steps.clone_from(&self.steps);
        next.steps.push(step.clone());
        Ok(next)
    }
}
