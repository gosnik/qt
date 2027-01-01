//! A local production plan. No upload credential, carousel review or delivery state.
use super::{Binding, Manager, Record, digest, outline::Outline, read, write};
use crate::workbench::publisher;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub words: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Direction {
    pub visual: String,
    pub accessibility: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    scope: String,
    episode: String,
    revision: String,
    title: String,
    cues: [Cue; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reel {
    source: Source,
    version: u64,
    pub directions: [Direction; 3],
    pub caption: String,
}

fn time(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}

impl Reel {
    pub fn title(&self) -> &str {
        &self.source.title
    }
    pub fn revision(&self) -> &str {
        &self.source.revision
    }
    pub fn cues(&self) -> &[Cue; 3] {
        &self.source.cues
    }

    fn validate(&self, complete: bool) -> Result<()> {
        ensure!(
            self.version > 0
                && self
                    .cues()
                    .windows(2)
                    .all(|p| p[0].start_ms < p[1].start_ms),
            "Invalid shot list"
        );
        for cue in self.cues() {
            ensure!(
                cue.start_ms < cue.end_ms
                    && !cue.words.trim().is_empty()
                    && cue.words.len() <= 16384
                    && !cue.words.contains('\0'),
                "Invalid spoken cue"
            );
        }
        for text in std::iter::once(&self.caption).chain(
            self.directions
                .iter()
                .flat_map(|d| [&d.visual, &d.accessibility]),
        ) {
            ensure!(
                text.len() <= 16384 && !text.contains('\0'),
                "Keep each direction and caption within 16 KiB"
            );
            ensure!(
                !complete || !text.trim().is_empty(),
                "Add a caption, visual direction and accessibility notes for every shot."
            );
        }
        Ok(())
    }

    /// The UI displays these exact bytes before the user requests a local export.
    pub fn handoff(&self) -> Result<String> {
        self.validate(true)?;
        let mut text = String::from("Reel shot list\n");
        for (i, (cue, d)) in self.cues().iter().zip(&self.directions).enumerate() {
            text.push_str(&format!(
                "\nShot {}   {} – {}\nSpoken text\n{}\nVisual direction\n{}\nAccessibility\n{}\n",
                i + 1,
                time(cue.start_ms),
                time(cue.end_ms),
                cue.words,
                d.visual,
                d.accessibility
            ));
        }
        text.push_str(&format!("\nReel caption\n{}\n", self.caption));
        Ok(text)
    }
}

impl Binding {
    fn reel_scope(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "instagram.reel.v1",
            &self.0.selection,
            self.campaign_key(),
        ))?))
    }

    fn read_reel(&self, m: &Manager) -> Result<Option<Reel>> {
        let plan: Option<Reel> = read(&self.file(m)?.with_extension("reel.json"))?;
        if let Some(plan) = &plan {
            ensure!(
                plan.source.scope == self.reel_scope()?,
                "Shot list belongs to another campaign"
            );
            plan.validate(false)?;
        }
        Ok(plan)
    }

    pub fn reel(&self, m: &Manager, root: &Path) -> Result<Option<Reel>> {
        let _lease = self.lease(m, root, true)?;
        self.read_reel(m)
    }

    pub fn create_reel(
        &self,
        m: &Manager,
        root: &Path,
        episode: &publisher::Binding,
        preview: &Outline,
        indices: [usize; 3],
    ) -> Result<Reel> {
        ensure!(
            indices[0] < indices[1] && indices[1] < indices[2] && indices[2] < preview.cues.len(),
            "Choose three distinct cues in order"
        );
        let source = self.outline(m, root, episode)?;
        ensure!(
            &source == preview,
            "Episode or campaign changed. Preview again."
        );
        let cue = |i: usize| -> Result<Cue> {
            Ok(Cue {
                start_ms: source.cues[i].0,
                end_ms: source.cue_end(i).context("Missing cue end")?,
                words: source.cues[i].1.clone(),
            })
        };
        let [a, b, c] = indices;
        let cues = [cue(a)?, cue(b)?, cue(c)?];
        let plan = Reel {
            source: Source {
                scope: self.reel_scope()?,
                episode: episode.queue_id().into(),
                revision: source.revision,
                title: source.title,
                cues,
            },
            version: 1,
            directions: Default::default(),
            caption: String::new(),
        };
        plan.validate(false)?;
        let _lease = self.lease(m, root, false)?;
        let _source = episode.pin_review(
            m,
            &self.0.selection,
            preview.episode_version,
            &preview.revision,
        )?;
        let current: Record = read(&self.file(m)?)?;
        ensure!(
            current.version == preview.destination_version,
            "Campaign changed. Preview again."
        );
        ensure!(
            self.read_reel(m)?.is_none(),
            "This campaign already has a Reel shot list. Open it or choose another campaign."
        );
        write(&self.file(m)?.with_extension("reel.json"), &plan)?;
        Ok(plan)
    }

    pub fn save_reel(&self, m: &Manager, root: &Path, mut plan: Reel) -> Result<Reel> {
        plan.validate(false)?;
        let _lease = self.lease(m, root, false)?;
        let current = self.read_reel(m)?.context("No saved shot list")?;
        ensure!(
            plan.version == current.version && plan.source == current.source,
            "Shot list changed. Reload it before saving."
        );
        plan.version = plan
            .version
            .checked_add(1)
            .context("Shot list version exhausted")?;
        write(&self.file(m)?.with_extension("reel.json"), &plan)?;
        Ok(plan)
    }

    pub fn export_reel(&self, m: &Manager, root: &Path, reviewed: &Reel) -> Result<PathBuf> {
        let root = root.canonicalize()?;
        let _lease = self.lease(m, &root, true)?;
        let saved = self.read_reel(m)?.context("No saved shot list")?;
        ensure!(
            saved == *reviewed,
            "Shot list changed. Save and review again."
        );
        let text = saved.handoff()?;
        let revision = digest(&serde_json::to_vec(&(
            "reel-shots.v1",
            &saved.source,
            &text,
        ))?);
        let output = root.join(format!("reel-shots-{revision}.txt"));
        let mut stage = tempfile::NamedTempFile::new_in(&root)?;
        stage.write_all(text.as_bytes())?;
        stage.as_file().sync_all()?;
        stage
            .persist_noclobber(&output)
            .context("Cannot replace an existing shot list export")?;
        #[cfg(not(windows))]
        crate::workbench::archive::sync_directory(&root)?;
        Ok(output)
    }
}
