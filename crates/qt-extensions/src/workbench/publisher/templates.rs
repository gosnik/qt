//! Templates carry editorial guidance, never release or upload authority.
//! Channel IDs are labels until verified separately through the host.
use super::{
    Binding, Record,
    release::{language, validate_channel},
};
use crate::workbench::{Manager, read, write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub channel: String,
    pub series: String,
    pub language: String,
    pub description: String,
    pub credits: String,
    pub tone: String,
    pub example: String,
    pub checks: String,
    version: u64,
}

impl Template {
    pub fn new(channel: String, series: String) -> Self {
        Self {
            channel,
            series,
            ..Self::default()
        }
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    fn same_key(&self, other: &Self) -> bool {
        self.channel == other.channel && self.series.to_lowercase() == other.series.to_lowercase()
    }

    fn validate(&self) -> Result<()> {
        validate_channel(&self.channel)?;
        ensure!(
            self.series.trim() == self.series
                && self.series.chars().count() <= 80
                && !self.series.chars().any(char::is_control),
            "Check the series name (up to 80 characters)"
        );
        ensure!(
            self.language.is_empty() || language(&self.language),
            "Use a language code such as en or en-GB"
        );
        ensure!(
            self.description.chars().count() + self.credits.chars().count() <= 5000
                && !self.description.contains(['<', '>', '\0'])
                && !self.credits.contains(['<', '>', '\0', '\n', '\r']),
            "Check the description and credits (5,000 characters maximum)"
        );
        for field in [&self.tone, &self.example, &self.checks] {
            ensure!(
                field.chars().count() <= 2000 && !field.contains('\0'),
                "Keep each private note within 2,000 characters"
            );
        }
        Ok(())
    }
}

impl Binding {
    pub fn templates(&self, m: &Manager, root: &Path) -> Result<Vec<Template>> {
        let _locks = self.lease(m, root, true)?;
        read(&self.project_file(m)?.with_extension("templates.json"))
    }

    pub fn save_template(
        &self,
        m: &Manager,
        root: &Path,
        mut draft: Template,
    ) -> Result<Vec<Template>> {
        draft.validate()?;
        let _locks = self.lease(m, root, false)?;
        let path = self.project_file(m)?.with_extension("templates.json");
        let mut entries: Vec<Template> = read(&path)?;
        let existing = entries.iter().position(|item| item.same_key(&draft));
        ensure!(
            existing.map_or(0, |index| entries[index].version) == draft.version,
            "Template changed. Refresh and inspect the latest version."
        );
        draft.version = draft
            .version
            .checked_add(1)
            .context("Template version exhausted")?;
        if let Some(index) = existing {
            entries[index] = draft;
        } else {
            entries.push(draft);
        }
        ensure!(
            serde_json::to_vec_pretty(&entries)?.len() <= 900_000,
            "Template library is full"
        );
        write(&path, &entries)?;
        Ok(entries)
    }

    /// Return a local, unsaved draft. Recheck both the preview and episode
    /// before filling gaps. A later template edit cannot alter this snapshot.
    pub fn apply_template(
        &self,
        m: &Manager,
        root: &Path,
        mut draft: Record,
        expected: &Template,
    ) -> Result<Record> {
        let _locks = self.lease(m, root, true)?;
        self.ensure_editable(m)?;
        let current: Record = read(&self.file(m)?)?;
        ensure!(
            draft.version() == current.version(),
            "Episode changed. Reload before applying a template."
        );
        let entries: Vec<Template> = read(&self.project_file(m)?.with_extension("templates.json"))?;
        expected.validate()?;
        ensure!(
            expected.version > 0 && entries.contains(expected),
            "Template changed. Refresh and review it again."
        );
        let meta = &mut draft.metadata;
        ensure!(
            meta.channel.is_empty() || meta.channel == expected.channel,
            "Choose a template for this channel"
        );
        for (target, source) in [
            (&mut meta.channel, &expected.channel),
            (&mut meta.language, &expected.language),
            (&mut meta.copy.description, &expected.description),
            (&mut meta.credits, &expected.credits),
        ] {
            if target.is_empty() {
                target.clone_from(source);
            }
        }
        draft.attach_template(expected.clone());
        Ok(draft)
    }
}
