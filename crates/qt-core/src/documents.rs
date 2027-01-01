//! Live document sessions for one local project. Views retain relative paths,
//! never private copies of the editable text. Disk access stays on file workers.

use crate::artifacts::{ArtifactBinding, ArtifactId, ArtifactStore, ContentRevision};
use crate::config::AgentHome;
use crate::editor_files::{EditorFile, EditorFileError, EditorFiles};
use crate::projects::ProjectStore;
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

mod group;
mod navigation;
pub use group::DraftChange;
pub use navigation::{NavigationPage, NavigationRow};

const RECOVERY_VERSION: u32 = 2;
const MAX_RECOVERY_TABS: usize = 100;
const MAX_RECOVERY_BYTES: usize = 16 * 1024 * 1024;
const MAX_RECOVERY_FILE_BYTES: u64 = MAX_RECOVERY_BYTES as u64 * 2;

/// Process-local precondition. Never serialize this as a durable revision.
/// Unique across projects and reopenings, including undo to identical text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Revision(u64);

impl Revision {
    fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Process-local identity of one exact open-document state.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DocumentVersion {
    pub session: Revision,
    pub revision: Revision,
}

/// A scalar range tied to one exact document state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentAnchor {
    version: DocumentVersion,
    span: [usize; 2],
}

impl DocumentVersion {
    pub fn anchor(self, span: [usize; 2]) -> DocumentAnchor {
        DocumentAnchor {
            version: self,
            span,
        }
    }
}

impl DocumentAnchor {
    pub fn resolve(self, doc: &Document) -> Option<[usize; 2]> {
        (self.version == doc.version()
            && self.span[0] <= self.span[1]
            && self.span[1] <= doc.text().chars().count())
        .then_some(self.span)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("document changed since the edit was prepared")]
pub struct StaleEdit;

#[derive(Debug, PartialEq, Eq)]
pub enum DiskUpdate {
    Unchanged,
    Reloaded,
    Conflict,
    Obsolete,
}

/// An immutable, one-shot request. Only an acknowledged save may advance the
/// disk baseline. This is intentionally independent of the current editor text.
pub struct Save {
    id: PathBuf,
    path: PathBuf,
    base: String,
    text: String,
}

impl Save {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn content_revision(&self) -> ContentRevision {
        ContentRevision::from_contents(&self.text)
    }

    pub fn write(&self, files: &EditorFiles) -> Result<(), EditorFileError> {
        if files.root().join(&self.path) != self.id {
            return Err(EditorFileError::EscapesRoot(self.path.clone()));
        }
        files.save(&self.path, &self.base, &self.text)
    }
}

struct Pending {
    current: Arc<Save>,
    queued: Option<String>,
}

pub struct Document {
    artifact: Option<ArtifactId>,
    baseline: Option<ContentRevision>,
    id: PathBuf,
    path: PathBuf,
    session: Revision,
    revision: Revision,
    validity: Arc<()>,
    disk_revision: Revision,
    base: String,
    text: String,
    conflict: bool,
    pending: Option<Pending>,
}

impl Document {
    /// Durable identity assigned by the project file worker. Untitled or
    /// unavailable files can still be edited without this binding.
    pub fn artifact(&self) -> Option<&ArtifactId> {
        self.artifact.as_ref()
    }
    pub fn baseline(&self) -> Option<&ContentRevision> {
        self.baseline.as_ref()
    }
    pub fn bind(&mut self, binding: ArtifactBinding, expected: Revision) -> Result<(), StaleEdit> {
        if self.id != binding.absolute_path
            || self.path != binding.path
            || self.disk_revision != expected
            || self.conflict
            || self.saving()
        {
            return Err(StaleEdit);
        }
        self.artifact = Some(binding.id);
        self.baseline = Some(binding.revision);
        Ok(())
    }

    /// Project-qualified identity, stable across dock moves and reopenings.
    pub fn id(&self) -> &Path {
        &self.id
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn session(&self) -> Revision {
        self.session
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    pub fn version(&self) -> DocumentVersion {
        DocumentVersion {
            session: self.session,
            revision: self.revision,
        }
    }
    /// A worker can test this weak marker immediately before acting on a
    /// snapshot. Editing, reloading, resolving or closing invalidates it.
    pub fn revision_marker(&self) -> std::sync::Weak<()> {
        Arc::downgrade(&self.validity)
    }
    pub fn disk_revision(&self) -> Revision {
        self.disk_revision
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn dirty(&self) -> bool {
        self.text != self.base
    }
    pub fn saving(&self) -> bool {
        self.pending.is_some()
    }
    pub fn conflict(&self) -> bool {
        self.conflict
    }

    /// Invoke only for a mutation, never to paint or inspect text. The
    /// exclusive borrow covers both validation and application.
    pub fn edit<T>(
        &mut self,
        expected: Revision,
        change: impl FnOnce(&mut String) -> T,
    ) -> Result<T, StaleEdit> {
        if expected != self.revision {
            return Err(StaleEdit);
        }
        Arc::make_mut(&mut self.validity);
        self.revision = Revision::fresh();
        Ok(change(&mut self.text))
    }

    pub fn observe_disk(&mut self, expected: Revision, contents: String) -> DiskUpdate {
        if expected != self.disk_revision || self.saving() {
            return DiskUpdate::Obsolete;
        }
        if contents == self.base {
            self.conflict = false;
            return DiskUpdate::Unchanged;
        }
        if self.dirty() && contents != self.text {
            self.conflict = true;
            return DiskUpdate::Conflict;
        }
        self.disk_revision = Revision::fresh();
        Arc::make_mut(&mut self.validity);
        self.revision = self.disk_revision;
        self.conflict = false;
        self.baseline = None;
        self.base = contents.clone();
        self.text = contents;
        DiskUpdate::Reloaded
    }

    /// Accept reviewed disk contents as the new save baseline, either keeping
    /// the draft for a deliberate overwrite or accepting the reviewed file.
    pub fn resolve_conflict(
        &mut self,
        expected: Revision,
        reviewed: EditorFile,
        keep_draft: bool,
    ) -> Result<(), StaleEdit> {
        if expected != self.revision
            || !self.conflict
            || self.saving()
            || reviewed.path != self.path
        {
            return Err(StaleEdit);
        }
        self.base = reviewed.contents;
        if !keep_draft {
            self.text.clone_from(&self.base);
        }
        self.baseline = Some(ContentRevision::from_contents(&self.base));
        self.conflict = false;
        self.session = Revision::fresh();
        self.disk_revision = Revision::fresh();
        Arc::make_mut(&mut self.validity);
        self.revision = Revision::fresh();
        Ok(())
    }

    pub fn request_save(&mut self) -> Option<Arc<Save>> {
        // A recovered draft whose disk baseline changed must be resolved by
        // the UI before it can replace the newer file.
        if self.conflict {
            return None;
        }
        if let Some(pending) = &mut self.pending {
            // A later explicit save may even undo the in-flight change.
            pending.queued = Some(self.text.clone());
            return None;
        }
        if !self.dirty() {
            return None;
        }
        Some(self.begin_save(self.text.clone()))
    }

    fn begin_save(&mut self, text: String) -> Arc<Save> {
        let current = Arc::new(Save {
            id: self.id.clone(),
            path: self.path.clone(),
            base: self.base.clone(),
            text,
        });
        self.pending = Some(Pending {
            current: current.clone(),
            queued: None,
        });
        current
    }

    pub fn finish_save(&mut self, request: &Arc<Save>, success: bool) -> Option<Arc<Save>> {
        self.finish_with_revision(request, success, None)
    }
    pub fn finish_with_revision(
        &mut self,
        request: &Arc<Save>,
        success: bool,
        revision: Option<ContentRevision>,
    ) -> Option<Arc<Save>> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(&p.current, request))
        {
            return None;
        }
        let pending = self.pending.take()?;
        self.disk_revision = Revision::fresh();
        if !success {
            return None;
        }
        self.baseline = revision;
        self.base.clone_from(&request.text);
        self.conflict = false;
        let next = pending.queued.filter(|t| t != &self.base)?;
        Some(self.begin_save(next))
    }
}

/// A tab persisted across an unclean editor shutdown.  Positions are Unicode
/// character offsets, rather than byte offsets, so they can be handed back to
/// a text view without reinterpreting UTF-8.
#[derive(Debug, Clone)]
pub struct RecoveryTab {
    pub path: PathBuf,
    pub selection: Option<[usize; 2]>,
    /// Strip position only. The ordered recovery list still ends in the active tab.
    pub position: Option<usize>,
    draft: Option<RecoveryDraft>,
}

#[derive(Debug, Clone)]
struct RecoveryDraft {
    artifact: Option<ArtifactId>,
    baseline: Option<ContentRevision>,
    base: String,
    text: String,
}

impl RecoveryTab {
    pub fn capture(doc: &Document, selection: Option<[usize; 2]>) -> Self {
        Self {
            path: doc.path.clone(),
            selection,
            position: None,
            // Do not copy or hash clean content on the UI caller's
            // thread. Clean tabs are reopened from disk after a restart.
            draft: doc.dirty().then(|| RecoveryDraft {
                artifact: doc.artifact.clone(),
                baseline: doc.baseline.clone(),
                base: doc.base.clone(),
                text: doc.text.clone(),
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryFile {
    version: u32,
    project_id: String,
    tabs: Vec<PersistedRecoveryTab>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedRecoveryTab {
    path: PathBuf,
    selection: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    position: Option<usize>,
    #[serde(flatten)]
    draft: Option<PersistedRecoveryDraft>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedRecoveryDraft {
    artifact: Option<ArtifactId>,
    baseline: ContentRevision,
    base: String,
    text: String,
}

impl From<&RecoveryTab> for PersistedRecoveryTab {
    fn from(tab: &RecoveryTab) -> Self {
        Self {
            path: tab.path.clone(),
            selection: tab.selection,
            position: tab.position,
            draft: tab.draft.as_ref().map(|draft| PersistedRecoveryDraft {
                artifact: draft.artifact.clone(),
                baseline: draft
                    .baseline
                    .clone()
                    .unwrap_or_else(|| ContentRevision::from_contents(&draft.base)),
                base: draft.base.clone(),
                text: draft.text.clone(),
            }),
        }
    }
}

/// Private, project-scoped draft recovery storage.  The held lock is a lease:
/// another process cannot open recovery for the same project until this value
/// is dropped.
pub struct RecoveryStore {
    path: PathBuf,
    project_id: String,
    lease: File,
    retained_dirty: Mutex<Vec<PersistedRecoveryTab>>,
    unavailable_last: Option<PathBuf>,
}

impl Drop for RecoveryStore {
    fn drop(&mut self) {
        // A concurrent fork can retain a duplicate handle until exec. Release
        // our lease explicitly so reopening does not depend on that timing.
        let _ = self.lease.unlock();
    }
}

impl RecoveryStore {
    pub fn open(
        home: &AgentHome,
        files: &EditorFiles,
    ) -> Result<(Self, Documents, Vec<RecoveryTab>)> {
        let root = files.root();
        let project_id = ProjectStore::new(home).identity(root)?;
        if project_id.is_empty()
            || !project_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            bail!("unsafe recovery project identity");
        }
        let directory = home.root().join("recovery");
        fs::create_dir_all(&directory)
            .with_context(|| format!("creating {}", directory.display()))?;
        let lock_path = directory.join(format!("{project_id}.lock"));
        let lease = open_private_lock(&lock_path)?;
        lease
            .try_lock()
            .with_context(|| format!("locking {}", lock_path.display()))?;
        let path = directory.join(format!("{project_id}.json"));
        let persisted = read_recovery(&path, &project_id)?;
        let mut store = Self {
            unavailable_last: persisted
                .tabs
                .last()
                .filter(|t| valid_recovery_tab(t))
                .map(|t| t.path.clone()),
            path,
            project_id,
            lease,
            retained_dirty: Mutex::new(Vec::new()),
        };
        let artifacts = ArtifactStore::open(home, root)?;
        let mut documents = Documents::new(root);
        let mut tabs = Vec::new();
        let mut retained = Vec::new();
        for saved in persisted.tabs {
            if !valid_recovery_tab(&saved) {
                if saved.draft.is_some() {
                    retained.push(saved);
                }
                continue;
            }
            let file = match files.load(&saved.path) {
                Ok(file) => file,
                Err(_) if saved.draft.is_some() => {
                    retained.push(saved);
                    continue;
                }
                Err(_) => continue,
            };
            let Some(draft) = saved.draft else {
                let binding = match artifacts.bind(&file) {
                    Ok(binding) => binding,
                    Err(_) => continue,
                };
                let doc = documents.open(file);
                let disk = doc.disk_revision();
                if doc.bind(binding, disk).is_err() {
                    continue;
                }
                tabs.push(RecoveryTab {
                    path: saved.path,
                    selection: saved.selection,
                    position: saved.position,
                    draft: None,
                });
                continue;
            };
            let binding = match artifacts.bind(&file) {
                Ok(binding) => binding,
                Err(_) => {
                    retained.push(PersistedRecoveryTab {
                        path: saved.path,
                        selection: saved.selection,
                        position: saved.position,
                        draft: Some(draft),
                    });
                    continue;
                }
            };
            if draft.artifact.as_ref().is_some_and(|id| id != &binding.id) {
                retained.push(PersistedRecoveryTab {
                    path: saved.path,
                    selection: saved.selection,
                    position: saved.position,
                    draft: Some(draft),
                });
                continue;
            }
            if binding.revision == ContentRevision::from_contents(&draft.text) {
                // The draft already reached disk (for example, a save won the
                // race immediately before a crash), so it is now clean.
                let doc = documents.open(file);
                let disk = doc.disk_revision();
                if doc.bind(binding, disk).is_err() {
                    retained.push(PersistedRecoveryTab {
                        path: saved.path,
                        selection: saved.selection,
                        position: saved.position,
                        draft: Some(draft),
                    });
                    continue;
                }
                tabs.push(RecoveryTab {
                    path: saved.path,
                    selection: saved.selection,
                    position: saved.position,
                    draft: None,
                });
                continue;
            }
            let changed = binding.revision != draft.baseline;
            let doc = documents.open(file);
            let disk = doc.disk_revision();
            if doc.bind(binding, disk).is_err() {
                retained.push(PersistedRecoveryTab {
                    path: saved.path,
                    selection: saved.selection,
                    position: saved.position,
                    draft: Some(draft),
                });
                continue;
            }
            doc.base = draft.base.clone();
            doc.text = draft.text.clone();
            doc.baseline = Some(draft.baseline.clone());
            doc.conflict = changed && doc.dirty();
            tabs.push(RecoveryTab {
                path: saved.path,
                selection: saved.selection,
                position: saved.position,
                draft: Some(RecoveryDraft {
                    artifact: draft.artifact,
                    baseline: Some(draft.baseline),
                    base: draft.base,
                    text: draft.text,
                }),
            });
        }
        *store
            .retained_dirty
            .lock()
            .map_err(|_| anyhow::anyhow!("recovery state lock poisoned"))? = retained;
        if tabs.last().map(|tab| &tab.path) == store.unavailable_last.as_ref() {
            store.unavailable_last = None;
        }
        Ok((store, documents, tabs))
    }

    /// Atomically replace the recovery snapshot.  An empty tab list is an
    /// acknowledgement that recovery is no longer needed.
    pub fn save(&self, tabs: &[RecoveryTab]) -> Result<()> {
        if tabs.len() > MAX_RECOVERY_TABS {
            bail!("too many recovery tabs");
        }
        let mut saved: Vec<_> = tabs.iter().map(PersistedRecoveryTab::from).collect();
        if saved.iter().any(|tab| !valid_recovery_tab(tab)) || has_duplicate_paths(&saved) {
            bail!("invalid recovery tab");
        }
        let mut retained = self
            .retained_dirty
            .lock()
            .map_err(|_| anyhow::anyhow!("recovery state lock poisoned"))?;
        retained.retain(|old| {
            !saved
                .iter()
                .any(|new| new.path == old.path && new.draft.is_some())
        });
        saved.retain(|new| new.draft.is_some() || !retained.iter().any(|old| old.path == new.path));
        saved.extend(retained.iter().cloned());
        if saved.is_empty() {
            fs::remove_file(&self.path)
                .or_else(|error| {
                    if error.kind() == io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(error)
                    }
                })
                .with_context(|| format!("clearing {}", self.path.display()))?;
            return Ok(());
        }
        if saved.len() > MAX_RECOVERY_TABS
            || saved.iter().map(recovery_tab_bytes).sum::<usize>() > MAX_RECOVERY_BYTES
        {
            bail!("recovery state is too large");
        }
        let value = serde_json::to_value(RecoveryFile {
            version: RECOVERY_VERSION,
            project_id: self.project_id.clone(),
            tabs: saved,
        })?;
        if serde_json::to_vec_pretty(&value)?.len() as u64 >= MAX_RECOVERY_FILE_BYTES {
            bail!("encoded recovery state is too large");
        }
        crate::config::write_json_atomic(&self.path, &value, true)
    }

    /// Last requested tab if the guarded load could not restore it at startup.
    pub fn unavailable_last(&self) -> Option<&Path> {
        self.unavailable_last.as_deref()
    }

    /// Number of dirty records retained because their file could not be safely
    /// reopened. These survive `save(&[])` until their path is available.
    pub fn retained_count(&self) -> usize {
        self.retained_dirty
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .len()
    }
}

fn open_private_lock(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

fn read_recovery(path: &Path, project_id: &str) -> Result<RecoveryFile> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(RecoveryFile {
                version: RECOVERY_VERSION,
                project_id: project_id.into(),
                tabs: Vec::new(),
            });
        }
        Err(error) => return Err(error).with_context(|| format!("opening {}", path.display())),
    };
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_RECOVERY_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading {}", path.display()))?;
    if bytes.len() as u64 > MAX_RECOVERY_FILE_BYTES {
        bail!("recovery state is too large at {}", path.display());
    }
    let text = String::from_utf8(bytes).with_context(|| format!("reading {}", path.display()))?;
    let state: RecoveryFile =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    if !matches!(state.version, 1 | RECOVERY_VERSION)
        || state.project_id != project_id
        || state.tabs.len() > MAX_RECOVERY_TABS
        || has_duplicate_paths(&state.tabs)
    {
        bail!("invalid recovery state at {}", path.display());
    }
    if state.tabs.iter().map(recovery_tab_bytes).sum::<usize>() > MAX_RECOVERY_BYTES {
        bail!("recovery state is too large");
    }
    Ok(state)
}

fn valid_recovery_tab(tab: &PersistedRecoveryTab) -> bool {
    !tab.path.as_os_str().is_empty()
        && !tab.path.is_absolute()
        && tab
            .path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        && tab
            .draft
            .as_ref()
            .is_none_or(|draft| ContentRevision::from_contents(&draft.base) == draft.baseline)
}

fn recovery_tab_bytes(tab: &PersistedRecoveryTab) -> usize {
    tab.draft
        .as_ref()
        .map_or(0, |draft| draft.base.len() + draft.text.len())
}

fn has_duplicate_paths(tabs: &[PersistedRecoveryTab]) -> bool {
    let mut paths = HashSet::with_capacity(tabs.len());
    tabs.iter().any(|tab| !paths.insert(&tab.path))
}

/// One store per project. Selection, ordering and visibility belong to the UI.
pub struct Documents {
    root: PathBuf,
    open: BTreeMap<PathBuf, Document>,
}

impl Documents {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            open: BTreeMap::new(),
        }
    }
    /// Use the normalized relative path supplied by EditorFiles::load.
    pub fn open(&mut self, file: EditorFile) -> &mut Document {
        self.open.entry(file.path.clone()).or_insert_with(|| {
            let session = Revision::fresh();
            Document {
                artifact: None,
                baseline: None,
                id: self.root.join(&file.path),
                path: file.path,
                session,
                revision: session,
                validity: Arc::new(()),
                disk_revision: session,
                base: file.contents.clone(),
                text: file.contents,
                conflict: false,
                pending: None,
            }
        })
    }
    pub fn get(&self, path: &Path) -> Option<&Document> {
        self.open.get(path)
    }
    pub fn get_mut(&mut self, path: &Path) -> Option<&mut Document> {
        self.open.get_mut(path)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Document> {
        self.open.values()
    }
    pub fn close(&mut self, path: &Path) -> bool {
        if self.get(path).is_some_and(|d| d.dirty() || d.saving()) {
            return false;
        }
        self.open.remove(path).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(text: &str) -> EditorFile {
        EditorFile {
            path: "scene.md".into(),
            contents: text.into(),
        }
    }

    #[test]
    fn anchors_reject_stale_other_and_reopened_documents() {
        let mut docs = Documents::new(Path::new("/project"));
        let doc = docs.open(scene("Aé🌊Z"));
        let anchor = doc.version().anchor([1, 3]);
        assert_eq!(anchor.resolve(doc), Some([1, 3]));
        assert_eq!(doc.version().anchor([3, 2]).resolve(doc), None);
        assert_eq!(doc.version().anchor([0, 5]).resolve(doc), None);
        assert_eq!(doc.version().anchor([4, 4]).resolve(doc), Some([4, 4]));
        doc.edit(doc.revision(), |s| *s = "Aø🌊Z".into()).unwrap();
        assert_eq!(anchor.resolve(doc), None);
        doc.edit(doc.revision(), |s| *s = "Aé🌊Z".into()).unwrap();
        assert_eq!(anchor.resolve(doc), None);
        let mut other = Documents::new(Path::new("/other"));
        assert_eq!(anchor.resolve(other.open(scene("Aé🌊Z"))), None);
        let mut reopened = Documents::new(Path::new("/project"));
        assert_eq!(anchor.resolve(reopened.open(scene("Aé🌊Z"))), None);
    }

    #[test]
    fn artifact_binding_rejects_sibling_and_obsolete_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let home = crate::AgentHome::new(dir.path().join("home"));
        let north = dir.path().join("north");
        let south = dir.path().join("south");
        std::fs::create_dir(&north).unwrap();
        std::fs::write(north.join("scene.md"), "first").unwrap();
        let binding = crate::artifacts::ArtifactStore::open(&home, &north)
            .unwrap()
            .bind(&scene("first"))
            .unwrap();
        let mut other = Documents::new(&south);
        let doc = other.open(scene("first"));
        assert!(doc.bind(binding.clone(), doc.disk_revision()).is_err());
        let mut docs = Documents::new(&north.canonicalize().unwrap());
        let doc = docs.open(scene("first"));
        let original = doc.disk_revision();
        doc.bind(binding.clone(), original).unwrap();
        doc.edit(doc.revision(), |text| text.push('!')).unwrap();
        let save = doc.request_save().unwrap();
        doc.edit(doc.revision(), |text| text.push('?')).unwrap();
        doc.finish_with_revision(&save, true, Some(save.content_revision()));
        assert_eq!(
            doc.baseline(),
            Some(&ContentRevision::from_contents("first!"))
        );
        assert!(doc.bind(binding, original).is_err());
        assert!(doc.dirty());
    }

    #[test]
    fn dispatched_snapshot_expires_on_unsaved_edit_and_close() {
        let mut docs = Documents::new(Path::new("/tmp/author"));
        let doc = docs.open(scene("Blue"));
        let marker = doc.revision_marker();
        doc.edit(doc.revision(), |s| s.push_str(" sea")).unwrap();
        assert!(marker.upgrade().is_none());
        let marker = doc.revision_marker();
        let path = doc.path().to_owned();
        drop(docs);
        assert!(marker.upgrade().is_none(), "{}", path.display());
    }

    #[test]
    fn stale_edits_and_reads_cannot_cross_project_or_session_boundaries() {
        let path = Path::new("scene.md");
        let mut a = Documents::new(Path::new("A"));
        let mut b = Documents::new(Path::new("B"));
        let doc = a.open(scene("original"));
        let id = doc.id().to_owned();
        let first = doc.revision();
        let disk = doc.disk_revision();
        let other = b.open(scene("original"));
        assert_ne!(other.id(), id);
        assert!(other.edit(first, |s| s.clear()).is_err());
        doc.edit(first, |s| s.push('!')).unwrap();
        assert!(doc.edit(first, |s| s.clear()).is_err());
        assert!(!a.close(path));
        let doc = a.open(scene("stale load"));
        assert_eq!(doc.text(), "original!");
        doc.edit(doc.revision(), |s| s.pop()).unwrap();
        assert!(!doc.dirty());
        assert!(a.close(path));
        let reopened = a.open(scene("new"));
        assert_eq!(reopened.id(), id);
        assert!(reopened.edit(first, |s| s.clear()).is_err());
        assert_eq!(
            reopened.observe_disk(disk, "late".into()),
            DiskUpdate::Obsolete
        );
        assert_eq!(reopened.text(), "new");
    }

    #[test]
    fn save_acknowledgement_preserves_edits_and_invalidates_old_disk_reads() {
        let mut docs = Documents::new(Path::new("work"));
        let doc = docs.open(scene("α"));
        let disk = doc.disk_revision();
        doc.edit(doc.revision(), |s| s.push('β')).unwrap();
        let first = doc.request_save().unwrap();
        doc.edit(doc.revision(), |s| s.pop()).unwrap();
        assert!(doc.request_save().is_none());
        assert!(!docs.close(Path::new("scene.md")));
        let doc = docs.get_mut(Path::new("scene.md")).unwrap();
        doc.edit(doc.revision(), |s| s.push('γ')).unwrap();
        let second = doc.finish_save(&first, true).unwrap();
        assert_eq!((&*second.base, &*second.text), ("αβ", "α"));
        doc.finish_save(&first, false);
        assert!(doc.saving());
        doc.finish_save(&second, true);
        assert_eq!(doc.observe_disk(disk, "late".into()), DiskUpdate::Obsolete);
        assert_eq!(
            doc.observe_disk(doc.disk_revision(), "external".into()),
            DiskUpdate::Conflict
        );
        assert!(doc.conflict());
        assert_eq!(doc.text(), "αγ");
        assert!(doc.dirty());
    }

    #[test]
    fn wrong_project_and_external_changes_refuse_writes_without_losing_text() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for dir in [&a, &b] {
            std::fs::write(dir.path().join("scene.md"), "initial").unwrap();
        }
        let files = EditorFiles::open(a.path()).unwrap();
        let other = EditorFiles::open(b.path()).unwrap();
        let mut docs = Documents::new(files.root());
        let doc = docs.open(files.load("scene.md").unwrap());
        doc.edit(doc.revision(), |s| *s = "draft".into()).unwrap();
        let save = doc.request_save().unwrap();
        assert!(matches!(
            save.write(&other),
            Err(EditorFileError::EscapesRoot(_))
        ));
        std::fs::write(a.path().join("scene.md"), "external").unwrap();
        assert!(matches!(
            save.write(&files),
            Err(EditorFileError::ExternalChange(_))
        ));
        doc.finish_save(&save, false);
        assert!(doc.dirty());
        assert_eq!(doc.text(), "draft");
        assert_eq!(files.load("scene.md").unwrap().contents, "external");
        assert_eq!(other.load("scene.md").unwrap().contents, "initial");
    }

    #[test]
    fn resolving_conflict_resets_epoch_and_guards_reviewed_baseline() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("scene.md"), "initial").unwrap();
        let files = EditorFiles::open(dir.path()).unwrap();
        let mut docs = Documents::new(files.root());
        let doc = docs.open(files.load("scene.md").unwrap());
        doc.edit(doc.revision(), |text| *text = "draft".into())
            .unwrap();
        let old_session = doc.session();
        let old_revision = doc.revision();
        let old_disk = doc.disk_revision();
        std::fs::write(dir.path().join("scene.md"), "reviewed").unwrap();
        assert_eq!(
            doc.observe_disk(doc.disk_revision(), "reviewed".into()),
            DiskUpdate::Conflict
        );
        doc.resolve_conflict(doc.revision(), files.load("scene.md").unwrap(), true)
            .unwrap();
        assert_eq!(doc.text(), "draft");
        assert_eq!(doc.base, "reviewed");
        assert!(!doc.conflict());
        assert_ne!(doc.session(), old_session);
        assert_ne!(doc.revision(), old_revision);
        assert_ne!(doc.disk_revision(), old_disk);
        let save = doc.request_save().unwrap();
        std::fs::write(dir.path().join("scene.md"), "changed after review").unwrap();
        assert!(matches!(
            save.write(&files),
            Err(EditorFileError::ExternalChange(_))
        ));
        assert!(
            doc.resolve_conflict(doc.revision(), scene("wrong path"), false)
                .is_err()
        );
    }

    #[test]
    fn recovery_restores_tab_order_and_dirty_text() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("first.md"), "one").unwrap();
        std::fs::write(project.join("second.md"), "two").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let (store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let first = docs.open(files.load("first.md").unwrap());
        first.edit(first.revision(), |text| text.push('!')).unwrap();
        let first_tab = RecoveryTab::capture(first, Some([1, 4]));
        let second = docs.open(files.load("second.md").unwrap());
        let tabs = vec![first_tab, RecoveryTab::capture(second, None)];
        store.save(&tabs).unwrap();
        drop(store);

        let (_store, docs, restored) = RecoveryStore::open(&home, &files).unwrap();
        assert_eq!(
            restored.iter().map(|tab| &tab.path).collect::<Vec<_>>(),
            vec![Path::new("first.md"), Path::new("second.md")]
        );
        assert_eq!(restored[0].selection, Some([1, 4]));
        assert_eq!(docs.get(Path::new("first.md")).unwrap().text(), "one!");
        assert!(docs.get(Path::new("first.md")).unwrap().dirty());
        assert!(!docs.get(Path::new("second.md")).unwrap().dirty());
        assert!(
            docs.get(Path::new("second.md"))
                .unwrap()
                .artifact()
                .is_some()
        );
    }

    #[test]
    fn legacy_recovery_upgrades_without_mixing_strip_order_and_activation() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("a.md"), "base").unwrap();
        fs::write(project.join("b.md"), "other").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let (store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let a = docs.open(files.load("a.md").unwrap());
        a.edit(a.revision(), |text| text.push('🌊')).unwrap();
        let first = RecoveryTab::capture(a, Some([5, 1]));
        let second = RecoveryTab::capture(docs.open(files.load("b.md").unwrap()), None);
        store.save(&[first, second]).unwrap();
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&fs::read(&store.path).unwrap()).unwrap();
        legacy["version"] = 1.into();
        assert!(legacy["tabs"][0].get("position").is_none());
        fs::write(&store.path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        drop(store);

        let (store, _, mut tabs) = RecoveryStore::open(&home, &files).unwrap();
        assert_eq!(tabs[0].position, None);
        tabs[0].position = Some(0);
        tabs[1].position = Some(1);
        tabs.swap(0, 1);
        store.save(&tabs).unwrap();
        drop(store);

        let (_, docs, restored) = RecoveryStore::open(&home, &files).unwrap();
        let active = restored.last().unwrap();
        assert_eq!(active.path, Path::new("a.md"));
        assert_eq!(active.position, Some(0));
        assert_eq!(active.selection, Some([5, 1]));
        assert_eq!(restored[0].position, Some(1));
        assert_eq!(docs.get(&active.path).unwrap().text(), "base🌊");
    }

    #[test]
    fn recovery_marks_changed_dirty_baseline_conflicted_and_unsaveable() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("note.md"), "base").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let (store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let doc = docs.open(files.load("note.md").unwrap());
        doc.edit(doc.revision(), |text| *text = "draft".into())
            .unwrap();
        store.save(&[RecoveryTab::capture(doc, None)]).unwrap();
        drop(store);
        std::fs::write(project.join("note.md"), "new disk").unwrap();

        let (_store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let doc = docs.get_mut(Path::new("note.md")).unwrap();
        assert_eq!(doc.text(), "draft");
        assert_eq!(doc.base, "base");
        assert!(doc.conflict());
        assert!(doc.request_save().is_none());
    }

    #[test]
    fn clean_recovery_tab_persists_no_document_contents() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("secret.md"), "do not copy this clean text").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let (store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let doc = docs.open(files.load("secret.md").unwrap());
        store.save(&[RecoveryTab::capture(doc, None)]).unwrap();
        let state = std::fs::read_to_string(
            std::fs::read_dir(home.root().join("recovery"))
                .unwrap()
                .map(|entry| entry.unwrap())
                .map(|entry| entry.path())
                .find(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                })
                .unwrap(),
        )
        .unwrap();
        assert!(!state.contains("do not copy this clean text"));
        drop(store);
        std::fs::rename(project.join("secret.md"), project.join("moved.md")).unwrap();
        let (store, _, tabs) = RecoveryStore::open(&home, &files).unwrap();
        assert!(tabs.is_empty());
        assert_eq!(store.unavailable_last(), Some(Path::new("secret.md")));
        assert_eq!(store.retained_count(), 0);
    }

    #[test]
    fn empty_save_retains_dirty_draft_that_could_not_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("lost.md"), "base").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let (store, mut docs, _) = RecoveryStore::open(&home, &files).unwrap();
        let doc = docs.open(files.load("lost.md").unwrap());
        doc.edit(doc.revision(), |text| *text = "unsaved draft".into())
            .unwrap();
        store.save(&[RecoveryTab::capture(doc, None)]).unwrap();
        drop(store);
        std::fs::remove_file(project.join("lost.md")).unwrap();

        let (store, _docs, tabs) = RecoveryStore::open(&home, &files).unwrap();
        assert!(tabs.is_empty());
        assert_eq!(store.retained_count(), 1);
        store.save(&[]).unwrap();
        let state = std::fs::read_to_string(
            std::fs::read_dir(home.root().join("recovery"))
                .unwrap()
                .map(|entry| entry.unwrap())
                .map(|entry| entry.path())
                .find(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                })
                .unwrap(),
        )
        .unwrap();
        assert!(state.contains("unsaved draft"));
    }
}
