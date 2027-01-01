//! Three-way review of an imported story. Only the incoming source supplies
//! headers, layout and passage order. Body choices never touch either file.
use super::source::TwineSource;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TwineResolution {
    Local,
    Incoming,
    Edited(String),
}

#[derive(Debug)]
pub struct TwineReimport {
    incoming: Arc<TwineSource>,
    retained: BTreeMap<String, String>,
    originals: BTreeMap<String, String>,
    conflicts: Vec<String>,
    changes: Vec<String>,
}

impl TwineSource {
    fn check_revision(&self, incoming: &Self) -> Result<()> {
        for key in ["ifid", "format", "format-version"] {
            ensure!(
                self.metadata()[key] == incoming.metadata()[key],
                "StoryData {key} changed. Open this as a separate story."
            );
        }
        ensure!(
            self.passages().len() <= 512
                && incoming.passages().len() <= 512
                && incoming.passages().iter().all(|p| p.within_preview_limit()),
            "Story exceeds passage preview limits"
        );
        Ok(())
    }

    /// Only missing and newly added names qualify. Do not infer identity
    /// from position, a similar body, passage order or a recycled HTML PID.
    pub fn rename_options(&self, incoming: &Self) -> Result<(Vec<String>, Vec<String>)> {
        self.check_revision(incoming)?;
        let replayed;
        let incoming = if self.steps.is_empty() {
            incoming
        } else {
            replayed = self.replay(Self::parse(incoming.original())?)?;
            &replayed
        };
        Ok(self.unmatched(incoming))
    }

    fn unmatched(&self, incoming: &Self) -> (Vec<String>, Vec<String>) {
        let missing = |a: &Self, b: &Self| {
            a.passages()
                .iter()
                .filter(|p| {
                    p.is_playable_for(a.format()) && !b.passages().iter().any(|q| p.name == q.name)
                })
                .map(|p| p.name.clone())
                .collect()
        };
        (missing(self, incoming), missing(incoming, self))
    }

    pub fn reimport(
        &self,
        incoming: Self,
        edits: &BTreeMap<String, String>,
    ) -> Result<TwineReimport> {
        self.reimport_with_renames(incoming, edits, &BTreeMap::new())
    }

    pub fn reimport_with_renames(
        &self,
        incoming: Self,
        edits: &BTreeMap<String, String>,
        renames: &BTreeMap<String, String>,
    ) -> Result<TwineReimport> {
        self.check_revision(&incoming)?;
        let mut incoming = self.replay(incoming)?;
        let mut changes = Vec::new();
        let mut targets = std::collections::BTreeSet::new();
        let (removed, added) = self.unmatched(&incoming);
        for (from, to) in renames {
            ensure!(
                removed.contains(from) && added.contains(to) && targets.insert(to),
                "Match each missing passage to a different new passage"
            );
            super::arrange::safe(to)?;
            let old = self
                .passages
                .iter()
                .find(|p| &p.name == from)
                .context("Missing original passage")?;
            let new = incoming
                .passages
                .iter_mut()
                .find(|p| &p.name == to)
                .context("Missing incoming passage")?;
            new.id.clone_from(&old.id);
            incoming.external_ids.insert(to.clone(), old.id.clone());
            changes.push(format!("Renamed · {from} → {to}"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for p in incoming.passages() {
            ensure!(
                ids.insert(&p.id),
                "Incoming source reuses a renamed passage identity"
            );
            if let Some(old) = self.passages().iter().find(|q| p.id == q.id) {
                ensure!(
                    old.name == p.name || renames.get(&old.name) == Some(&p.name),
                    "Incoming source reuses a previous passage name. Confirm its identity first."
                );
            }
        }
        if self.title() != incoming.title() || self.metadata() != incoming.metadata() {
            changes.push("Story title or metadata changed".into());
        }
        // Compare all three bodies in the incoming names. Apply typed
        // patches independently to the common base and the local draft so
        // inserted prose cannot shift a target range or create a false conflict.
        let projections = if renames.is_empty() || edits.is_empty() {
            None
        } else {
            Some((
                super::harlowe::Targets::new(self)?,
                super::harlowe::Targets::new(&self.edited_twee(edits)?)?,
            ))
        };
        let mut retained = BTreeMap::new();
        let mut originals = BTreeMap::new();
        for (name, body) in edits {
            let base = self
                .passages()
                .iter()
                .find(|p| &p.name == name)
                .context("Unknown draft passage")?;
            if body == &base.body {
                continue;
            }
            let other = incoming
                .passages()
                .iter()
                .find(|p| p.id == base.id)
                .with_context(|| {
                    format!("{name} was removed or renamed. Match it before reimport.")
                })?;
            let (original, local) = if let Some((before, after)) = &projections {
                (
                    before.retarget(name, &base.body, renames)?,
                    after.retarget(name, body, renames)?,
                )
            } else {
                (base.body.clone(), body.clone())
            };
            if local == other.body || local == original {
                continue;
            }
            if other.body != original {
                originals.insert(other.name.clone(), original);
            }
            retained.insert(other.name.clone(), local);
        }
        let conflicts = originals.keys().cloned().collect();
        for (i, p) in self.passages().iter().enumerate() {
            let Some((j, q)) = incoming
                .passages()
                .iter()
                .enumerate()
                .find(|(_, q)| p.id == q.id)
            else {
                changes.push(format!("Removed · {}", p.name));
                continue;
            };
            if let (Some(before), Some(after)) = (p.part, q.part)
                && before != after
            {
                changes.push(format!("{} · file {} → {}", q.name, before + 1, after + 1));
            }
            if i != j {
                changes.push(format!("Reordered · {}", q.name));
            }
            if p.metadata != q.metadata || p.tags != q.tags {
                changes.push(format!("Map or tags · {}", q.name));
            }
            if p.body != q.body {
                changes.push(format!("Text · {}", q.name));
            }
        }
        for q in incoming.passages() {
            if !self.passages().iter().any(|p| p.id == q.id) {
                changes.push(format!("Added · {}", q.name));
            }
        }
        Ok(TwineReimport {
            incoming: Arc::new(incoming),
            retained,
            originals,
            conflicts,
            changes,
        })
    }
}

impl TwineReimport {
    pub fn incoming(&self) -> &TwineSource {
        &self.incoming
    }
    pub fn source(&self) -> Arc<TwineSource> {
        self.incoming.clone()
    }
    /// Exactly the texts that the resolution will compare and retain.
    pub fn conflict_bodies(&self, name: &str) -> Option<(&str, &str)> {
        Some((self.originals.get(name)?, self.retained.get(name)?))
    }
    pub fn conflicts(&self) -> &[String] {
        &self.conflicts
    }
    pub fn changes(&self) -> &[String] {
        &self.changes
    }
    pub fn resolve(
        &self,
        path: &Path,
        decisions: &BTreeMap<String, TwineResolution>,
    ) -> Result<BTreeMap<String, String>> {
        ensure!(
            decisions.keys().eq(self.conflicts.iter()),
            "Resolve exactly the listed conflicts first"
        );
        let mut merged = self.retained.clone();
        for (name, choice) in decisions {
            match choice {
                TwineResolution::Local => (),
                TwineResolution::Incoming => {
                    merged.remove(name);
                }
                TwineResolution::Edited(text) => {
                    merged.insert(name.clone(), text.clone());
                }
            }
        }
        merged.retain(|name, body| {
            !self
                .incoming
                .passages()
                .iter()
                .any(|p| p.name == *name && p.body == *body)
        });
        self.incoming.edited_twee(&merged)?;
        ensure!(
            self.incoming.matches_disk(path)?,
            "Incoming source changed during review. Cancel and compare again."
        );
        Ok(merged)
    }
}
