//! One pure compute call per project. The OS releases the lease on process
//! exit, so recovery never needs to infer liveness from a PID or timeout.
use super::{Manager, providers::Choice, read, write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    Running,
    Interrupted,
    Acknowledged,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub request_id: String,
    pub generation: u64,
    pub package_digest: String,
    pub provider_digest: String,
    pub backend: Choice,
    pub input_digest: String,
    pub outcome: Outcome,
}

pub(super) struct Journal {
    lease: File,
    path: PathBuf,
    records: Vec<Record>,
}

impl Drop for Journal {
    fn drop(&mut self) {
        // Explicitly end the claim before close. A child between fork and
        // exec may briefly hold another descriptor for this open file.
        let _ = self.lease.unlock();
    }
}

impl Journal {
    fn open(path: PathBuf) -> Result<Self> {
        Self::try_open(path)?.context("provider journal unavailable or project compute busy")
    }

    /// Inspect without competing with an active invocation. A busy journal
    /// can be read atomically, but only the exclusive holder may recover it.
    pub(super) fn inspect(path: PathBuf) -> Result<Vec<Record>> {
        if !path.try_exists()? {
            return Ok(vec![]);
        }
        match Self::try_open(path.clone())? {
            Some(mut journal) => Ok(std::mem::take(&mut journal.records)),
            None => read(&path),
        }
    }

    fn try_open(path: PathBuf) -> Result<Option<Self>> {
        fs::create_dir_all(path.parent().context("missing journal directory")?)?;
        let lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        match lease.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        let mut records: Vec<Record> = read(&path)?;
        if let Some(last) = records.last_mut().filter(|r| r.outcome == Outcome::Running) {
            last.outcome = Outcome::Interrupted;
            write(&path, &records)?;
        }
        Ok(Some(Self {
            lease,
            path,
            records,
        }))
    }

    pub(super) fn begin(&mut self, record: Record) -> Result<()> {
        ensure!(
            !self
                .records
                .iter()
                .any(|r| r.outcome == Outcome::Interrupted
                    && r.provider_digest == record.provider_digest),
            "provider quarantined after interruption; inspect workbench jobs before acknowledging"
        );
        while self.records.len() >= 64 {
            let index = self
                .records
                .iter()
                .position(|r| r.outcome != Outcome::Interrupted)
                .context("inspect interrupted providers before starting more jobs")?;
            self.records.remove(index);
        }
        self.records.push(record);
        write(&self.path, &self.records)
    }
    pub(super) fn finish(&mut self, outcome: Outcome) -> Result<()> {
        self.records
            .last_mut()
            .context("missing running job")?
            .outcome = outcome;
        write(&self.path, &self.records)
    }
    fn acknowledge(&mut self, id: &str) -> Result<()> {
        let record = self
            .records
            .iter_mut()
            .find(|r| r.request_id == id && r.outcome == Outcome::Interrupted)
            .context("no matching interrupted request")?;
        record.outcome = Outcome::Acknowledged;
        write(&self.path, &self.records)
    }
}

impl Manager {
    pub(super) fn journal(&self, selection: &Path) -> Result<Journal> {
        Journal::open(
            self.root
                .join("jobs")
                .join(selection.file_name().context("missing project key")?),
        )
    }
    pub fn provider_history(&self, project: &Path) -> Result<serde_json::Value> {
        let journal = self.journal(&self.selection(project)?)?;
        Ok(serde_json::to_value(&journal.records)?)
    }
    pub fn acknowledge_interruption(&self, project: &Path, id: &str) -> Result<()> {
        self.journal(&self.selection(project)?)?.acknowledge(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_requires_exclusive_lease_and_protects_quarantine_from_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Journal::open(dir.path().join("project.json"));
        let job = |id: u64, digest: &str| Record {
            request_id: id.to_string(),
            generation: 1,
            backend: Choice::Wasm,
            package_digest: String::new(),
            provider_digest: digest.into(),
            input_digest: String::new(),
            outcome: Outcome::Running,
        };
        let mut live = open().unwrap();
        live.begin(job(0, "a")).unwrap();
        assert!(open().is_err());
        let inspect = || Journal::inspect(dir.path().join("project.json")).unwrap();
        assert!(matches!(inspect()[0].outcome, Outcome::Running));
        drop(live);
        assert!(matches!(inspect()[0].outcome, Outcome::Interrupted));
        let mut recovered = open().unwrap();
        for i in 1..67 {
            recovered.begin(job(i, "b")).unwrap();
            recovered.finish(Outcome::Succeeded).unwrap();
        }
        assert_eq!(recovered.records.len(), 64);
        assert!(recovered.begin(job(68, "a")).is_err());
        assert!(recovered.acknowledge("66").is_err());
        recovered.acknowledge("0").unwrap();
        drop(recovered);
        open().unwrap().begin(job(69, "a")).unwrap();
    }
}
