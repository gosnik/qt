//! Edits apply to the imported source alone. Never enumerate project files or
//! merge author notes, route state or player saves into an exported story.
use super::source::TwineSource;
#[cfg(not(any(unix, windows)))]
use crate::book::ensure_no_symlink_components;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, fmt::Write, io::Read, path::Path};

impl TwineSource {
    pub fn open(path: &Path) -> Result<Self> {
        Self::parse(&Self::read_input(path)?)
    }

    pub(super) fn read_input(path: &Path) -> Result<String> {
        #[cfg(any(unix, windows))]
        let file = crate::book::anchored::Parent::open(path)?.read()?;
        #[cfg(not(any(unix, windows)))]
        let file = {
            ensure_no_symlink_components(path)?;
            ensure!(path.is_file(), "Choose a regular Twine or Twee file");
            std::fs::File::open(path)?
        };
        let mut text = String::new();
        file.take(16 * 1024 * 1024 + 1).read_to_string(&mut text)?;
        ensure!(
            text.len() <= 16 * 1024 * 1024 && !text.contains('\0'),
            "Invalid or oversized Twine source"
        );
        Ok(text)
    }

    /// Preserve the original Twee headers, whitespace and all unedited bytes.
    /// For published HTML, emit only decoded story data, never the player.
    pub fn edited_twee(&self, edits: &BTreeMap<String, String>) -> Result<Self> {
        ensure!(
            self.format() == crate::TwineFormat::Harlowe339
                || self.scripts().iter().all(|s| s.trim().is_empty()),
            "Story scripts require target runtime review"
        );
        let draft = self.draft_twee(edits)?;
        draft.validate_dialect()?;
        Ok(draft)
    }

    pub(super) fn validate_dialect(&self) -> Result<()> {
        match self.format() {
            crate::TwineFormat::Harlowe339 => {
                let start = self.metadata()["start"].as_str().unwrap_or("Start");
                ensure!(
                    self.passages()
                        .iter()
                        .any(|p| p.name == start && !p.is_stylesheet() && !p.is_script()),
                    "Choose a passage as the starting point."
                );
            }
            crate::TwineFormat::SugarCube2373 => {
                self.sugarcube()?;
            }
            crate::TwineFormat::Other => anyhow::bail!(
                "{} is source-only. Choose Harlowe 3.3.9 or SugarCube 2.37.3 in Twine before editing.",
                self.format_label()
            ),
        }
        Ok(())
    }

    /// Review the same conversion as preview, without running any imported
    /// code. HTML story scripts are never carried into the converted draft.
    pub fn sugarcube_issues(
        &self,
        edits: &BTreeMap<String, String>,
    ) -> Result<Vec<crate::sugarcube::Issue>> {
        let draft = self.draft_twee(edits)?;
        let scripted = self.scripts().iter().any(|s| !s.trim().is_empty());
        Ok(draft.passage_issues(scripted))
    }

    pub(super) fn draft_twee(&self, edits: &BTreeMap<String, String>) -> Result<Self> {
        ensure!(self.passages().len() <= 512, "Too many preview passages");
        for (name, body) in edits {
            let p = self
                .passages()
                .iter()
                .find(|p| p.name == *name)
                .with_context(|| format!("Unknown passage {name}"))?;
            ensure!(
                body.len() <= p.body_limit() && !body.lines().any(|l| l.starts_with("::")),
                "{name}: a passage body cannot contain a header or exceed {} KiB",
                p.body_limit() / 1024
            );
        }
        let mut text = String::new();
        if self.passages().iter().all(|p| p.body_range.is_some()) {
            let newline = if self.original().contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let mut cursor = 0;
            for p in self.passages() {
                if let Some(body) = edits.get(&p.name) {
                    let range = p.body_range.as_ref().context("Missing source range")?;
                    text.push_str(&self.original()[cursor..range.start]);
                    if !text.ends_with('\n') && !body.is_empty() {
                        text.push_str(newline);
                    }
                    text.push_str(body);
                    if self.original()[range.end..].starts_with("::") && !text.ends_with('\n') {
                        text.push_str(newline);
                    }
                    cursor = range.end;
                }
            }
            text.push_str(&self.original()[cursor..]);
        } else {
            let mut meta = self.metadata().clone();
            let map = meta.as_object_mut().context("Invalid story data")?;
            for key in ["name", "startnode", "creator", "creator-version", "hidden"] {
                map.remove(key);
            }
            writeln!(
                text,
                ":: StoryTitle\n{}\n\n:: StoryData\n{}",
                self.title(),
                serde_json::to_string_pretty(&meta)?
            )?;
            for p in self.passages() {
                ensure!(
                    !p.name.contains(['\n', '\r', '[', ']', '{', '}', '\\'])
                        && p.tags.iter().all(|s| !s.contains(['[', ']', '\\'])),
                    "Unsupported Twee header for {}",
                    p.name
                );
                write!(text, "\n:: {}", p.name)?;
                if !p.tags.is_empty() {
                    write!(text, " [{}]", p.tags.join(" "))?;
                }
                let mut header = p.metadata.clone();
                let map = header.as_object_mut().context("Invalid passage header")?;
                for key in ["name", "tags", "pid"] {
                    map.remove(key);
                }
                writeln!(text, " {header}\n{}", edits.get(&p.name).unwrap_or(&p.body))?;
            }
        }
        let mut updated = Self::parse(&text)?;
        ensure!(
            updated.title() == self.title() && updated.passages().len() == self.passages().len(),
            "Ambiguous story conversion"
        );
        for (p, q) in self.passages().iter().zip(&mut updated.passages) {
            ensure!(
                p.name == q.name
                    && p.tags == q.tags
                    && edits
                        .get(&p.name)
                        .unwrap_or(&p.body)
                        .trim_end_matches(['\r', '\n'])
                        == q.body,
                "{}: ambiguous passage conversion",
                p.name
            );
            q.part = p.part;
            q.id.clone_from(&p.id);
        }
        updated.external_ids.clone_from(&self.external_ids);
        updated.steps.clone_from(&self.steps);
        updated.parts.clone_from(&self.parts);
        updated.disk_revision = self.disk_revision;
        Ok(updated)
    }

    pub fn export_edited(
        &self,
        source: &Path,
        destination: &Path,
        edits: &BTreeMap<String, String>,
    ) -> Result<()> {
        let output = self.edited_twee(edits)?;
        ensure!(
            self.matches_disk(source)?,
            "Source changed on disk. Use Reimport changes before exporting."
        );
        crate::package::new_edition(destination, "twee", output.original().as_bytes())
    }
}
