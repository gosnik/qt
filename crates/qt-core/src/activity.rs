//! Durable, deliberately small run lifecycle records.
//!
//! This is separate from Pi session history: it records only the project,
//! session, opaque run id, and lifecycle outcome.  In particular it must not
//! become another copy of a conversation or tool log.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::config::AgentHome;
use crate::projects::ProjectStore;

mod journal;
use journal::Journal;
pub use journal::{ActivityCursor, ActivityEvent, ActivitySnapshot, ActivitySpan, LiveRun};

const ACTIVITY_DIR: &str = "activity";
const RECORDS_FILE: &str = "runs.json";
const MAX_RECORDS_PER_SESSION: usize = 64;

/// The terminal state of a run.
#[derive(Copy, Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

/// A terminal run which should be shown after a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredRun {
    pub project: PathBuf,
    pub session: String,
    pub id: String,
    pub outcome: RunOutcome,
}

/// Local storage for lifecycle records.  The store is synchronous so callers
/// should use it from their existing background work boundary.
#[derive(Debug, Clone)]
pub struct ActivityStore {
    directory: PathBuf,
    home: AgentHome,
    remove_completed: bool,
}

/// An exclusive claim on one running record.  Dropping it without `finish`
/// intentionally leaves the run recoverable as interrupted on a later start.
pub struct RunLease {
    store: ActivityStore,
    id: String,
    _lock: RunLock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    project: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_identity: Option<String>,
    session: String,
    id: String,
    state: State,
    sequence: u64,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Running,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
    Dismissed,
}

impl State {
    fn from_outcome(outcome: RunOutcome) -> Self {
        match outcome {
            RunOutcome::Completed => Self::Completed,
            RunOutcome::Failed => Self::Failed,
            RunOutcome::Cancelled => Self::Cancelled,
            RunOutcome::Interrupted => Self::Interrupted,
        }
    }

    fn outcome(self) -> Option<RunOutcome> {
        match self {
            Self::Failed => Some(RunOutcome::Failed),
            Self::Interrupted => Some(RunOutcome::Interrupted),
            _ => None,
        }
    }
}

/// Serializes index read-modify-write operations between processes.
struct IndexLock {
    file: fs::File,
}

/// Held for the complete lifetime of a live run, rather than merely while a
/// record is written.  That lets recovery distinguish another window from a
/// process which disappeared without a terminal update.
struct RunLock {
    file: fs::File,
}

impl ActivityStore {
    pub fn new(home: &AgentHome) -> Self {
        Self {
            directory: home.root().join(ACTIVITY_DIR),
            home: home.clone(),
            remove_completed: false,
        }
    }

    /// A separate durable journal for user decisions associated with a
    /// project. It shares project move recovery with run activity.
    pub fn decisions(home: &AgentHome) -> Self {
        Self {
            directory: home.root().join(ACTIVITY_DIR).join("decisions"),
            home: home.clone(),
            remove_completed: true,
        }
    }

    /// Begin a uniquely identified run and hold its liveness lock.
    pub fn begin(&self, project: &Path, session: &str) -> Result<RunLease> {
        self.start(project, session, None, None)
    }

    /// Reserve a desktop prompt before starting any model or tool work. Quotas
    /// are shared by windows using this home. Decisions use a separate stream.
    pub fn admit_prompt(&self, project: &Path, session: &str) -> Result<RunLease> {
        self.start(project, session, Some((8, 32)), None)
    }

    pub(crate) fn admit_cancellable(
        &self,
        project: &Path,
        session: &str,
        cancel: &CancellationToken,
    ) -> Result<RunLease> {
        self.start(project, session, Some((8, 32)), Some(cancel))
    }

    fn start(
        &self,
        project: &Path,
        session: &str,
        limits: Option<(usize, usize)>,
        cancel: Option<&CancellationToken>,
    ) -> Result<RunLease> {
        let project = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        let project_identity = ProjectStore::new(&self.home).identity(&project).ok();
        let session = session.to_owned();
        let id = run_id();
        let _index = IndexLock::acquire_for_run(&self.index_path(), cancel)?;
        let mut journal = self.read_journal()?;
        let records = &mut journal.records;
        if let Some((per_project, total)) = limits {
            let mut live = 0;
            let mut owned = 0;
            for record in records.iter().filter(|r| r.state == State::Running) {
                // Ignore abandoned work immediately, even before the next
                // snapshot publishes its interrupted transition.
                if RunLock::acquire(&self.run_lock_path(&record.id), true)?.is_some() {
                    continue;
                }
                live += 1;
                if same_project(record, &project, project_identity.as_deref()) {
                    owned += 1;
                }
                if owned >= per_project || live >= total {
                    bail!("Too many active prompts. Wait for a run to finish and retry.");
                }
            }
        }
        let lock = RunLock::acquire(&self.run_lock_path(&id), false)?
            .ok_or_else(|| anyhow!("run lock unexpectedly unavailable"))?;
        if self.remove_completed {
            // A decision owner denotes one request. Retrying it replaces an
            // older terminal result, but never evicts a still-live lease.
            records.retain(|record| {
                record.state == State::Running
                    || record.session != session
                    || !same_project(record, &project, project_identity.as_deref())
            });
        }
        records.push(Record {
            project,
            project_identity,
            session,
            id: id.clone(),
            state: State::Running,
            sequence: 0,
        });
        journal.append(journal.records.len() - 1, false, self.remove_completed)?;
        compact(&mut journal.records);
        self.write_journal(&journal)?;
        Ok(RunLease {
            store: self.clone(),
            id,
            _lock: lock,
        })
    }

    /// Mark abandoned runs as interrupted, excluding records locked by a
    /// different live window, then return the latest attention-worthy record
    /// for each project/session.
    pub fn recover(&self) -> Result<Vec<RecoveredRun>> {
        Ok(self.snapshot(None)?.attention)
    }

    /// Read one coherent version. A dead process cannot publish a final
    /// event, so probe leases even if the previous cursor is current.
    pub fn snapshot(&self, cursor: Option<&ActivityCursor>) -> Result<ActivitySnapshot> {
        let _index = IndexLock::acquire(&self.index_path())?;
        let mut journal = self.read_journal()?;
        let projects = ProjectStore::new(&self.home).identity_paths();
        let mut changed = false;
        for index in 0..journal.records.len() {
            let record = &mut journal.records[index];
            if let Some(identity) = &record.project_identity
                && let Some(path) = projects.get(identity)
                && &record.project != path
            {
                record.project = path.clone();
                journal.append(index, true, self.remove_completed)?;
                changed = true;
            }
            let record = &mut journal.records[index];
            if record.state == State::Running
                && RunLock::acquire(&self.run_lock_path(&record.id), true)?.is_some()
            {
                record.state = State::Interrupted;
                journal.append(index, false, self.remove_completed)?;
                changed = true;
            }
        }
        if changed {
            compact(&mut journal.records);
            self.write_journal(&journal)?;
        }
        self.remove_unowned_locks()?;
        // An unrelated folder can reuse an old path. Retain the evidence
        // without exposing it in that folder's activity list.
        journal.records.retain(|record| {
            record
                .project_identity
                .as_ref()
                .is_none_or(|id| projects.contains_key(id))
        });
        let timeline = journal.timeline(&projects, self.remove_completed);
        Ok(journal.snapshot(cursor, timeline))
    }

    /// Dismiss the currently latest record for this project/session.  An id
    /// from an older run is deliberately a no-op, preventing a stale UI click
    /// from hiding newer work.
    pub fn dismiss(&self, project: &Path, session: &str, id: &str) -> Result<()> {
        let _index = IndexLock::acquire(&self.index_path())?;
        let mut journal = self.read_journal()?;
        let records = &mut journal.records;
        let project = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        let identity = ProjectStore::new(&self.home).identity(&project).ok();
        if let Some(index) = records
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                record.session == session && same_project(record, &project, identity.as_deref())
            })
            .max_by_key(|(_, record)| record.sequence)
            .map(|(index, _)| index)
            && records[index].id == id
            && records[index].state.outcome().is_some()
        {
            records[index].state = State::Dismissed;
            journal.append(index, false, self.remove_completed)?;
            if self.remove_completed {
                journal.records.retain(|saved| saved.id != id);
            }
            self.write_journal(&journal)?;
        }
        Ok(())
    }

    fn index_path(&self) -> PathBuf {
        self.directory.join(RECORDS_FILE)
    }

    fn run_lock_path(&self, id: &str) -> PathBuf {
        self.directory.join(format!("{id}.lock"))
    }

    fn read_journal(&self) -> Result<Journal> {
        let path = self.index_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        let journal = Journal::parse(&text)
            .with_context(|| format!("parsing activity records {}", path.display()))?;
        if text.trim().is_empty() || text.trim_start().starts_with('[') {
            self.write_journal(&journal)?;
        }
        Ok(journal)
    }

    fn write_journal(&self, journal: &Journal) -> Result<()> {
        crate::config::write_json_atomic(&self.index_path(), &serde_json::to_value(journal)?, true)
    }

    /// Remove lock files which are no longer held by a live lease.  Lock file
    /// names are validated before use so a damaged index cannot escape this
    /// directory.
    fn remove_unowned_locks(&self) -> Result<()> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error).with_context(|| self.directory.display().to_string()),
        };
        for entry in entries {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(id) = name.strip_suffix(".lock") else {
                continue;
            };
            if !valid_run_id(id) || name == format!("{RECORDS_FILE}.lock") {
                continue;
            }
            let path = entry.path();
            if let Some(lock) = RunLock::acquire(&path, true)? {
                drop(lock);
                if let Err(error) = fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(error).with_context(|| path.display().to_string());
                }
            }
        }
        Ok(())
    }
}

fn same_project(record: &Record, project: &Path, identity: Option<&str>) -> bool {
    match (record.project_identity.as_deref(), identity) {
        (Some(saved), Some(current)) => saved == current,
        _ => record.project == project,
    }
}

impl RunLease {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn finish(self, outcome: RunOutcome) -> Result<()> {
        let _index = IndexLock::acquire(&self.store.index_path())?;
        let mut journal = self.store.read_journal()?;
        let records = &mut journal.records;
        if let Some(index) = records.iter().position(|record| record.id == self.id) {
            records[index].state = State::from_outcome(outcome);
            journal.append(index, false, self.store.remove_completed)?;
            if self.store.remove_completed && outcome == RunOutcome::Completed {
                journal.records.retain(|record| record.id != self.id);
            }
            compact(&mut journal.records);
            self.store.write_journal(&journal)?;
        }
        // Keep the index locked while releasing the descriptor before unlinking.
        drop(self._lock);
        if let Err(error) = fs::remove_file(self.store.run_lock_path(&self.id))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).with_context(|| "removing activity run lock");
        }
        Ok(())
    }
}

impl IndexLock {
    fn acquire(index: &Path) -> Result<Self> {
        Self::acquire_for_run(index, None)
    }

    fn acquire_for_run(index: &Path, cancel: Option<&CancellationToken>) -> Result<Self> {
        let parent = index.parent().context("activity index has no parent")?;
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        let file = open_lock(&lock_path(index))?;
        if let Some(cancel) = cancel {
            loop {
                if cancel.is_cancelled() {
                    bail!("Admission cancelled");
                }
                match file.try_lock() {
                    Ok(()) => break,
                    Err(fs::TryLockError::WouldBlock) => {
                        std::thread::sleep(std::time::Duration::from_millis(10))
                    }
                    Err(fs::TryLockError::Error(e)) => return Err(e.into()),
                }
            }
        } else {
            file.lock()
                .with_context(|| format!("locking activity index {}", index.display()))?;
        }
        Ok(Self { file })
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl RunLock {
    /// `nonblocking` returns `Ok(None)` when another window owns the run.
    fn acquire(path: &Path, nonblocking: bool) -> Result<Option<Self>> {
        let parent = path.parent().context("run lock has no parent")?;
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        let file = open_lock(path)?;
        if nonblocking {
            match file.try_lock() {
                Ok(()) => Ok(Some(Self { file })),
                Err(std::fs::TryLockError::WouldBlock) => Ok(None),
                Err(std::fs::TryLockError::Error(error)) => {
                    Err(anyhow!("locking {}: {error}", path.display()))
                }
            }
        } else {
            file.lock()
                .with_context(|| format!("locking activity run {}", path.display()))?;
            Ok(Some(Self { file }))
        }
    }
}

impl Drop for RunLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn open_lock(path: &Path) -> Result<fs::File> {
    if !path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name == format!("{RECORDS_FILE}.lock")
                || name.strip_suffix(".lock").is_some_and(valid_run_id)
        })
    {
        bail!("invalid activity lock path {}", path.display());
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .with_context(|| format!("opening activity lock {}", path.display()))?;
    secure(path)?;
    Ok(file)
}

fn lock_path(index: &Path) -> PathBuf {
    let mut path = index.as_os_str().to_owned();
    path.push(".lock");
    PathBuf::from(path)
}

fn secure(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn compact(records: &mut Vec<Record>) {
    records.sort_by_key(|record| record.sequence);
    let mut kept: HashMap<(PathBuf, String), usize> = HashMap::new();
    records.reverse();
    records.retain(|record| {
        // A live lease is never disposable merely because an older terminal
        // history is full. Its lock is the recovery authority.
        if record.state == State::Running {
            return true;
        }
        let count = kept
            .entry((record.project.clone(), record.session.clone()))
            .or_default();
        *count += 1;
        *count <= MAX_RECORDS_PER_SESSION
    });
    records.reverse();
}

fn latest_attention(records: &[Record]) -> Vec<RecoveredRun> {
    let mut latest: HashMap<(&Path, &str), &Record> = HashMap::new();
    for record in records {
        let key = (record.project.as_path(), record.session.as_str());
        if latest
            .get(&key)
            .is_none_or(|current| current.sequence < record.sequence)
        {
            latest.insert(key, record);
        }
    }
    let mut runs: Vec<_> = latest
        .into_values()
        .filter_map(|record| {
            record.state.outcome().map(|outcome| RecoveredRun {
                project: record.project.clone(),
                session: record.session.clone(),
                id: record.id.clone(),
                outcome,
            })
        })
        .collect();
    runs.sort_by(|left, right| {
        left.project
            .cmp(&right.project)
            .then_with(|| left.session.cmp(&right.session))
    });
    runs
}

fn run_id() -> String {
    let a: u64 = rand::random();
    let b: u64 = rand::random();
    let a = (a & 0xFFFF_FFFF_FFFF_0FFF) | 0x0000_0000_0000_4000;
    let b = (b & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000;
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xFFFF,
        a & 0xFFFF,
        b >> 48,
        b & 0xFFFF_FFFF_FFFF
    )
}

fn valid_run_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_respects_project_and_global_live_leases_across_windows() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let north = dir.path().join("north");
        let south = dir.path().join("south");
        fs::create_dir(&north).unwrap();
        fs::create_dir(&south).unwrap();
        let first = ActivityStore::new(&home);
        let second = ActivityStore::new(&home);
        let admit = |store: &ActivityStore, path: &Path, thread| {
            store.start(path, thread, Some((1, 2)), None)
        };
        let a = admit(&first, &north, "a").unwrap();
        assert!(admit(&second, &north, "b").is_err());
        let b = admit(&second, &south, "b").unwrap();
        assert!(admit(&first, dir.path(), "c").is_err());
        drop(a);
        let c = admit(&second, &north, "c").unwrap();
        assert_eq!(first.recover().unwrap().len(), 1);
        b.finish(RunOutcome::Completed).unwrap();
        c.finish(RunOutcome::Completed).unwrap();
        assert!(first.snapshot(None).unwrap().live.is_empty());
    }

    #[test]
    fn finishes_and_recovers_only_the_latest_failure() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path());
        let store = ActivityStore::new(&home);
        let project = temp.path().join("project");
        let first = store.begin(&project, "one").unwrap();
        first.finish(RunOutcome::Failed).unwrap();
        let second = store.begin(&project, "one").unwrap();
        let id = second.id().to_owned();
        second.finish(RunOutcome::Cancelled).unwrap();
        assert!(store.recover().unwrap().is_empty());
        let third = store.begin(&project, "one").unwrap();
        drop(third);
        assert_eq!(
            store.recover().unwrap(),
            vec![RecoveredRun {
                project,
                session: "one".into(),
                id: store
                    .read_journal()
                    .unwrap()
                    .records
                    .last()
                    .unwrap()
                    .id
                    .clone(),
                outcome: RunOutcome::Interrupted,
            }]
        );
        let names: Vec<_> = fs::read_dir(&store.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| name == "runs.json" || name == "runs.json.lock")
        );
        store
            .dismiss(temp.path().join("project").as_path(), "one", &id)
            .unwrap();
        assert_eq!(store.recover().unwrap().len(), 1);
    }

    #[test]
    fn live_lease_is_not_recovered_and_stale_dismiss_does_not_hide_newer_run() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path());
        let store = ActivityStore::new(&home);
        let project = temp.path().join("project");
        let lease = store.begin(&project, "one").unwrap();
        assert!(store.recover().unwrap().is_empty());
        lease.finish(RunOutcome::Failed).unwrap();
        let failed = store.recover().unwrap().pop().unwrap();
        let next = store.begin(&project, "one").unwrap();
        let next_id = next.id().to_owned();
        next.finish(RunOutcome::Failed).unwrap();
        store.dismiss(&project, "one", &failed.id).unwrap();
        assert_eq!(store.recover().unwrap()[0].id, next_id);
        store.dismiss(&project, "one", &next_id).unwrap();
        assert!(store.recover().unwrap().is_empty());
    }

    #[test]
    fn records_exclude_sensitive_run_content_and_are_bounded() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path());
        let store = ActivityStore::new(&home);
        let project = temp.path().join("project");
        for _ in 0..(MAX_RECORDS_PER_SESSION + 4) {
            let lease = store.begin(&project, "session").unwrap();
            lease.finish(RunOutcome::Completed).unwrap();
        }
        let text = fs::read_to_string(store.index_path()).unwrap();
        assert!(!text.contains("prompt"));
        assert_eq!(
            store.read_journal().unwrap().records.len(),
            MAX_RECORDS_PER_SESSION
        );
        let names: Vec<_> = fs::read_dir(&store.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| name == "runs.json" || name == "runs.json.lock")
        );
    }

    #[cfg(unix)]
    #[test]
    fn recovered_and_dismissed_runs_follow_a_verified_project_move() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path().join("home"));
        let store = ActivityStore::new(&home);
        let old = temp.path().join("old");
        let new = temp.path().join("new");
        fs::create_dir(&old).unwrap();
        if fs::metadata(&old).unwrap().created().is_err() {
            return;
        }
        let lease = store.begin(&old, "one").unwrap();
        let id = lease.id().to_owned();
        lease.finish(RunOutcome::Failed).unwrap();

        fs::rename(&old, &new).unwrap();
        ProjectStore::new(&home).identity(&new).unwrap();
        let recovered = store.recover().unwrap();
        assert_eq!(recovered[0].project, new.canonicalize().unwrap());
        store.dismiss(&new, "one", &id).unwrap();
        assert!(store.recover().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unrelated_replacement_cannot_inherit_interrupted_reviews() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path().join("home"));
        let project = temp.path().join("work");
        fs::create_dir(&project).unwrap();
        if fs::metadata(&project).unwrap().created().is_err() {
            return;
        }
        let store = ActivityStore::decisions(&home);
        drop(store.begin(&project, "pending").unwrap());
        fs::rename(&project, temp.path().join("original")).unwrap();
        fs::create_dir(&project).unwrap();
        assert!(store.recover().unwrap().is_empty());
    }

    #[test]
    fn decisions_use_an_isolated_journal() {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path());
        let decisions = ActivityStore::decisions(&home);
        let runs = ActivityStore::new(&home);
        let project = temp.path().join("project");
        let lease = decisions.begin(&project, "decision-owner").unwrap();
        lease.finish(RunOutcome::Failed).unwrap();
        assert_eq!(decisions.recover().unwrap().len(), 1);
        assert!(runs.recover().unwrap().is_empty());
    }
}
