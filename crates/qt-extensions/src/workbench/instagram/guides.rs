//! Private account-bound editorial guides; reuse never grants publication authority.
use super::{Binding, Manager, Record, digest, read, write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guide {
    pub account: String,
    pub name: String,
    pub brief: String,
    pub voice: String,
    pub visual: String,
    pub purposes: [String; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<[(u16, u16); 3]>,
    version: u64,
    scope: String,
}

impl Guide {
    pub fn new(account: String, name: String) -> Self {
        Self {
            account,
            name,
            ..Self::default()
        }
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    fn validate(&self) -> Result<()> {
        for (name, value) in [("account", &self.account), ("guide name", &self.name)] {
            ensure!(
                !value.is_empty()
                    && value.trim() == value
                    && value.chars().count() <= 128
                    && !value.chars().any(char::is_control),
                "Check {name}"
            );
        }
        for text in [&self.brief, &self.voice, &self.visual]
            .into_iter()
            .chain(self.purposes.iter())
        {
            ensure!(
                text.len() <= 16 * 1024 && !text.contains('\0'),
                "Guide fields must be at most 16 KiB without NUL"
            );
        }
        ensure!(
            self.layout
                .is_none_or(|positions| positions.iter().all(|&(x, y)| x <= 1000 && y <= 1000)),
            "Crop positions must be within 0–1000"
        );
        Ok(())
    }
    fn key_matches(&self, other: &Self) -> bool {
        self.account == other.account && self.name.eq_ignore_ascii_case(&other.name)
    }
}

impl Binding {
    fn guide_scope(&self, guide: &Guide) -> Result<String> {
        let path = self
            .0
            .selection
            .to_str()
            .context("Invalid project identity")?;
        Ok(digest(&serde_json::to_vec(&(
            path,
            &guide.account,
            guide.name.to_ascii_lowercase(),
        ))?))
    }
    fn guide_file(&self, m: &Manager) -> Result<std::path::PathBuf> {
        Ok(self.0.file(m, "instagram")?.with_extension("guides.json"))
    }
    fn guide_entries(&self, m: &Manager) -> Result<Vec<Guide>> {
        let entries: Vec<Guide> = read(&self.guide_file(m)?)?;
        ensure!(entries.len() <= 64, "Guide library exceeds limit");
        for (i, guide) in entries.iter().enumerate() {
            guide.validate()?;
            ensure!(
                guide.scope == self.guide_scope(guide)?
                    && guide.version > 0
                    && !entries[..i].iter().any(|other| guide.key_matches(other)),
                "Invalid guide library"
            );
        }
        Ok(entries)
    }
    pub fn guides(&self, m: &Manager, root: &Path) -> Result<Vec<Guide>> {
        let _lease = self.lease(m, root, true)?;
        self.guide_entries(m)
    }
    pub fn save_guide(&self, m: &Manager, root: &Path, mut guide: Guide) -> Result<Vec<Guide>> {
        guide.validate()?;
        let _lease = self.lease(m, root, false)?;
        let mut entries = self.guide_entries(m)?;
        let existing = entries.iter().position(|item| item.key_matches(&guide));
        let scope = self.guide_scope(&guide)?;
        ensure!(
            existing.map_or(0, |i| entries[i].version) == guide.version
                && (guide.version == 0 && guide.scope.is_empty() || guide.scope == scope),
            "Guide changed. Refresh and review it again."
        );
        guide.version = guide
            .version
            .checked_add(1)
            .context("Guide version exhausted")?;
        guide.scope = scope;
        if let Some(index) = existing {
            entries[index] = guide;
        } else {
            ensure!(entries.len() < 64, "Guide library is full");
            entries.push(guide);
        }
        ensure!(
            serde_json::to_vec_pretty(&entries)?.len() <= 512 * 1024,
            "Guide library is full"
        );
        write(&self.guide_file(m)?, &entries)?;
        Ok(entries)
    }
    /// Fill blank fields in an unsaved carousel; the caller separately saves or reviews it.
    pub fn apply_guide(
        &self,
        m: &Manager,
        root: &Path,
        mut draft: Record,
        guide: &Guide,
    ) -> Result<Record> {
        let _lease = self.check_apply(m, root, &draft, guide)?;
        if draft.draft.brief.trim().is_empty() && !guide.brief.trim().is_empty() {
            draft.draft.brief.clone_from(&guide.brief);
        }
        for (card, purpose) in draft.draft.cards.iter_mut().zip(&guide.purposes) {
            if card.purpose.trim().is_empty() && !purpose.trim().is_empty() {
                card.purpose.clone_from(purpose);
            }
        }
        Ok(draft)
    }

    /// Apply only reviewed crop positions to the unsaved draft.
    pub fn apply_layout(
        &self,
        m: &Manager,
        root: &Path,
        mut draft: Record,
        guide: &Guide,
    ) -> Result<Record> {
        let _lease = self.check_apply(m, root, &draft, guide)?;
        let positions = guide.layout.context("This guide has no saved layout")?;
        for (card, (x, y)) in draft.draft.cards.iter_mut().zip(positions) {
            card.x = x;
            card.y = y;
        }
        Ok(draft)
    }

    fn check_apply(
        &self,
        m: &Manager,
        root: &Path,
        draft: &Record,
        guide: &Guide,
    ) -> Result<Vec<crate::workbench::WorkbenchLock>> {
        let lease = self.lease(m, root, true)?;
        let current: Record = read(&self.file(m)?)?;
        ensure!(
            draft.version == current.version,
            "Carousel changed. Reload before applying a guide."
        );
        ensure!(
            guide.version > 0 && self.guide_entries(m)?.contains(guide),
            "Guide changed. Refresh and review it again."
        );
        ensure!(
            draft.draft.account == guide.account,
            "Choose a guide for the selected account"
        );
        Ok(lease)
    }
}
