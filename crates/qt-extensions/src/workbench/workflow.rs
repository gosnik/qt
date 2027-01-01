//! A host projection of one registered owner's committed storage. No script
//! invocation (including "show") is necessary to inspect the workflow.
use super::{Manager, Pin, Selection, Workbench, read, storage};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Binding {
    path: PathBuf,
    owner: Pin,
    generation: u64,
    view: String,
}

impl Workbench {
    pub fn workflow_binding(&self) -> Option<&Binding> {
        self.workflow.as_ref()
    }
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Snapshot {
    #[serde(skip)]
    pub revision: u64,
    #[serde(default)]
    pub runs: Vec<Run>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Run {
    pub id: String,
    pub artifact_id: String,
    pub artifact_revision: String,
    pub revision_evidence: String,
    pub status: String,
    pub steps: Vec<Step>,
    pub cancel_reason: Option<String>,
    pub checklist: Option<Checklist>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Checklist {
    pub artifact_identity: bool,
    pub revision_evidence: bool,
    pub no_source_read: bool,
    pub outcome_reviewed: bool,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct Step {
    pub id: String,
    pub summary: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
}

fn valid(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 256
}

impl Snapshot {
    fn validate(&self) -> Result<()> {
        ensure!(self.runs.len() <= 8, "Too many workflow runs");
        let mut ids = BTreeSet::new();
        for run in &self.runs {
            ensure!(
                ids.insert(&run.id)
                    && [
                        &run.id,
                        &run.artifact_id,
                        &run.artifact_revision,
                        &run.revision_evidence
                    ]
                    .into_iter()
                    .all(|s| valid(s)),
                "Invalid workflow identity or evidence"
            );
            ensure!(
                matches!(
                    run.status.as_str(),
                    "collecting" | "reviewed" | "completed" | "cancelled"
                ),
                "Unknown workflow status"
            );
            ensure!(
                (run.status == "cancelled") == run.cancel_reason.is_some()
                    && run.cancel_reason.as_deref().is_none_or(valid),
                "Invalid cancellation"
            );
            if let Some(c) = &run.checklist {
                ensure!(
                    run.status != "collecting"
                        && c.artifact_identity
                        && c.revision_evidence
                        && c.no_source_read
                        && c.outcome_reviewed,
                    "Incomplete workflow review"
                );
            } else {
                ensure!(
                    matches!(run.status.as_str(), "collecting" | "cancelled"),
                    "Missing workflow review"
                );
            }
            ensure!(run.steps.len() <= 16, "Too many workflow steps");
            let mut prior = BTreeSet::new();
            for step in &run.steps {
                let mut seen = BTreeSet::new();
                ensure!(
                    step.depends_on
                        .iter()
                        .all(|p| prior.contains(p) && seen.insert(p)),
                    "Invalid workflow dependency"
                );
                ensure!(
                    valid(&step.id) && valid(&step.summary) && prior.insert(step.id.clone()),
                    "Invalid workflow step"
                );
            }
        }
        Ok(())
    }
}

impl Binding {
    pub(super) fn new(path: &Path, state: &Selection, id: &str, view: &str) -> Self {
        Self {
            path: path.into(),
            owner: state.active[id].clone(),
            generation: state.generation,
            view: view.into(),
        }
    }
    pub fn view(&self) -> &str {
        &self.view
    }

    pub fn read(&self, manager: &Manager, project: &Path) -> Result<Snapshot> {
        ensure!(
            std::env::var_os("QT_SAFE_MODE").is_none(),
            "Workflow disabled in safe mode"
        );
        ensure!(
            manager.selection(project)? == self.path,
            "Workflow belongs to a different project"
        );
        let _project = manager.project_lease(&self.path, true)?;
        let state: Selection = read(&self.path)?;
        let owner = &self.owner;
        ensure!(
            state.generation == self.generation
                && state.active.get(&owner.id) == Some(owner)
                && owner.grants.contains(storage::GRANT),
            "Workflow selection changed. Reload project packages."
        );
        let head = state
            .data
            .get(&owner.id)
            .context("Missing workflow storage")?;
        let mut leases = Vec::new();
        let mut pending = vec![owner.id.clone()];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let pin = state
                .active
                .get(&id)
                .context("Missing workflow dependency")?;
            leases.push(manager.lease(&pin.digest, true)?);
            let package = manager.verify_pin(&id, pin, &manager.enabled()?)?;
            if id == owner.id {
                ensure!(
                    package.manifest().plugin.state_schema == Some(head.schema),
                    "Workflow schema changed"
                );
            }
            pending.extend(package.manifest().dependencies.keys().cloned());
        }
        let mut snapshot: Snapshot =
            serde_json::from_value(manager.snapshot(&self.path, &owner.id, head)?)?;
        snapshot.revision = head.revision;
        snapshot.validate()?;
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests;
