//! Durable identities for project-confined editor artifacts.
//!
//! This deliberately stores no document contents.  The artifact id records a
//! user-visible file's identity within one project, while a content revision
//! is a SHA-256 digest of the text which was just read.  State belongs below
//! the agent home, keyed by [`ProjectStore`]'s move-aware project identity.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use crate::config::AgentHome;
use crate::editor_files::EditorFile;
use crate::projects::ProjectStore;

const ARTIFACTS_DIR: &str = "artifacts";
const STORE_VERSION: u32 = 1;

/// An opaque, durable identity for one file in one project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArtifactId(String);

impl ArtifactId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ArtifactId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A deterministic SHA-256 revision of an artifact's UTF-8 contents.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentRevision(String);

impl ContentRevision {
    /// Calculate a revision for text read from the project filesystem.
    pub fn from_contents(contents: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(contents.as_bytes());
        Self(format!("sha256:{:x}", hasher.finalize()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContentRevision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The durable identity and observed content revision of an editor read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactBinding {
    pub id: ArtifactId,
    pub revision: ContentRevision,
    /// Project-relative path from the [`EditorFile`] which was bound.
    pub path: PathBuf,
    /// Canonical-project-root-qualified path for crate-internal ownership
    /// checks. This is not a public cross-project capability.
    pub(crate) absolute_path: PathBuf,
}

/// Errors from the synchronous artifact worker API.
#[derive(Debug, Error)]
pub enum ArtifactError {
    #[error("project root is not a directory: {0}")]
    NotDirectory(PathBuf),
    #[error("artifact path must be non-empty, project-relative, and contain no `.` or `..`: {0}")]
    InvalidPath(PathBuf),
    #[error("symlinks are not permitted in artifact paths: {0}")]
    Symlink(PathBuf),
    #[error("artifact path escapes its project: {0}")]
    EscapesProject(PathBuf),
    #[error("artifact path is not a regular file: {0}")]
    NotFile(PathBuf),
    #[error("artifact store belongs to a different project")]
    CrossProject,
    #[error("artifact store is malformed: {0}")]
    MalformedStore(String),
    #[error("artifact already has a different path: {0}")]
    PathConflict(PathBuf),
    #[error("I/O error for {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("could not determine project identity: {0}")]
    ProjectIdentity(String),
}

/// Synchronous, durable identity storage for one canonical local project.
///
/// Use [`Self::bind`] only after `EditorFiles::load` has returned an
/// [`EditorFile`]. Callers must run this API off the UI thread.
#[derive(Debug, Clone)]
pub struct ArtifactStore {
    marker: Option<String>,
    root: PathBuf,
    directory: PathBuf,
    project_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedStore {
    version: u32,
    project_id: String,
    artifacts: Vec<PersistedArtifact>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersistedArtifact {
    path: PathBuf,
    id: ArtifactId,
    /// The filesystem object observed at `path`. Older records deliberately
    /// omit this, so they retain their path-based behavior but cannot be
    /// recovered after an out-of-band move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    marker: Option<String>,
}

struct StoreLock(File);

impl Drop for StoreLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl ArtifactStore {
    /// Open identity storage for `project_root`. The project root is
    /// canonicalized and its stable `ProjectStore` identity keys the store,
    /// so a verified project move retains the same artifact identities.
    pub fn open(home: &AgentHome, project_root: &Path) -> Result<Self, ArtifactError> {
        let root = project_root
            .canonicalize()
            .map_err(|source| ArtifactError::Io {
                path: project_root.to_path_buf(),
                source,
            })?;
        if !root.is_dir() {
            return Err(ArtifactError::NotDirectory(root));
        }
        let project_id = ProjectStore::new(home)
            .identity(&root)
            .map_err(|error| ArtifactError::ProjectIdentity(error.to_string()))?;
        if !valid_project_id(&project_id) {
            return Err(ArtifactError::MalformedStore(
                "project identity is not a safe store name".into(),
            ));
        }
        let directory = home.root().join(ARTIFACTS_DIR);
        ensure_directory(&directory)?;
        Ok(Self {
            marker: crate::projects::directory_marker(&root),
            root,
            directory,
            project_id,
        })
    }

    /// Bind a successfully read editor file to its stable artifact id and
    /// return the revision of exactly the supplied contents.
    pub fn bind(&self, file: &EditorFile) -> Result<ArtifactBinding, ArtifactError> {
        self.require_regular_file(&file.path)?;
        let marker = file_marker(&self.root.join(&file.path));
        let _lock = self.lock()?;
        let mut store = self.read_store()?;
        let mut changed = false;
        let id = if let Some(index) = store
            .artifacts
            .iter()
            .position(|record| record.path == file.path)
        {
            let record = &mut store.artifacts[index];
            if record.marker != marker {
                record.marker = marker.clone();
                changed = true;
            }
            record.id.clone()
        } else {
            // A marker match is only enough when it identifies one stored
            // object and its former name is absent. In particular, an extant
            // old name may be a copy or hard-link alias, not a rename.
            let moved = marker.as_ref().and_then(|marker| {
                let mut matches = store
                    .artifacts
                    .iter()
                    .enumerate()
                    .filter(|(_, record)| record.marker.as_ref() == Some(marker));
                let (index, candidate) = matches.next()?;
                (matches.next().is_none() && path_is_missing(&self.root.join(&candidate.path)))
                    .then_some(index)
            });
            if let Some(index) = moved {
                let record = &mut store.artifacts[index];
                record.path = file.path.clone();
                record.marker = marker.clone();
                changed = true;
                record.id.clone()
            } else {
                let id = ArtifactId(new_artifact_id());
                store.artifacts.push(PersistedArtifact {
                    path: file.path.clone(),
                    id: id.clone(),
                    marker: marker.clone(),
                });
                changed = true;
                id
            }
        };
        if changed {
            self.write_store(&store)?;
        }
        Ok(ArtifactBinding {
            id,
            revision: ContentRevision::from_contents(&file.contents),
            path: file.path.clone(),
            absolute_path: self.root.join(&file.path),
        })
    }

    /// Move an existing identity from `from` to `to` after an explicit,
    /// project-confined file rename. `to` must now be a regular non-symlink.
    pub fn rename(&self, from: &Path, to: &Path) -> Result<(), ArtifactError> {
        self.validate_relative(from)?;
        self.require_regular_file(to)?;
        let _lock = self.lock()?;
        let mut store = self.read_store()?;
        let Some(index) = store
            .artifacts
            .iter()
            .position(|record| record.path == from)
        else {
            return Ok(());
        };
        if store.artifacts.iter().any(|record| record.path == to) {
            return Err(ArtifactError::PathConflict(to.to_path_buf()));
        }
        store.artifacts[index].path = to.to_path_buf();
        store.artifacts[index].marker = file_marker(&self.root.join(to));
        self.write_store(&store)
    }

    fn store_path(&self) -> PathBuf {
        self.directory.join(format!("{}.json", self.project_id))
    }

    fn lock(&self) -> Result<StoreLock, ArtifactError> {
        ensure_directory(&self.directory)?;
        let path = self
            .directory
            .join(format!("{}.json.lock", self.project_id));
        reject_symlink(&path)?;
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options.open(&path).map_err(|source| ArtifactError::Io {
            path: path.clone(),
            source,
        })?;
        file.lock()
            .map_err(|source| ArtifactError::Io { path, source })?;
        Ok(StoreLock(file))
    }

    fn read_store(&self) -> Result<PersistedStore, ArtifactError> {
        let path = self.store_path();
        reject_symlink(&path)?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(PersistedStore {
                    version: STORE_VERSION,
                    project_id: self.project_id.clone(),
                    artifacts: Vec::new(),
                });
            }
            Err(source) => return Err(ArtifactError::Io { path, source }),
        };
        let store: PersistedStore = serde_json::from_str(&text)
            .map_err(|error| ArtifactError::MalformedStore(error.to_string()))?;
        validate_store(&store, &self.project_id)?;
        Ok(store)
    }

    fn write_store(&self, store: &PersistedStore) -> Result<(), ArtifactError> {
        validate_store(store, &self.project_id)?;
        let path = self.store_path();
        reject_symlink(&path)?;
        let value = serde_json::to_value(store)
            .map_err(|error| ArtifactError::MalformedStore(error.to_string()))?;
        crate::config::write_json_atomic(&path, &value, true).map_err(|error| ArtifactError::Io {
            path,
            source: io::Error::other(error.to_string()),
        })
    }

    fn validate_relative(&self, relative: &Path) -> Result<(), ArtifactError> {
        if relative.as_os_str().is_empty() || relative.is_absolute() {
            return Err(ArtifactError::InvalidPath(relative.to_path_buf()));
        }
        if relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(ArtifactError::InvalidPath(relative.to_path_buf()));
        }
        Ok(())
    }

    fn require_regular_file(&self, relative: &Path) -> Result<(), ArtifactError> {
        self.validate_relative(relative)?;
        reject_symlink(&self.root)?;
        if self.root.canonicalize().as_ref().ok() != Some(&self.root)
            || crate::projects::directory_marker(&self.root) != self.marker
        {
            return Err(ArtifactError::CrossProject);
        }
        let mut current = self.root.clone();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                unreachable!("validated path components")
            };
            current.push(name);
            let metadata = fs::symlink_metadata(&current).map_err(|source| ArtifactError::Io {
                path: current.clone(),
                source,
            })?;
            if metadata.file_type().is_symlink() {
                return Err(ArtifactError::Symlink(current));
            }
        }
        if current.canonicalize().as_ref().ok() != Some(&current) {
            return Err(ArtifactError::EscapesProject(current));
        }
        if !fs::metadata(&current)
            .map_err(|source| ArtifactError::Io {
                path: current.clone(),
                source,
            })?
            .is_file()
        {
            return Err(ArtifactError::NotFile(current));
        }
        Ok(())
    }
}

fn ensure_directory(path: &Path) -> Result<(), ArtifactError> {
    reject_symlink(path)?;
    fs::create_dir_all(path).map_err(|source| ArtifactError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let metadata = fs::symlink_metadata(path).map_err(|source| ArtifactError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.file_type().is_symlink() {
        return Err(ArtifactError::Symlink(path.to_path_buf()));
    }
    if !metadata.is_dir() {
        return Err(ArtifactError::NotDirectory(path.to_path_buf()));
    }
    Ok(())
}

fn reject_symlink(path: &Path) -> Result<(), ArtifactError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(ArtifactError::Symlink(path.to_path_buf()))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ArtifactError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// A conservative durable file identity used solely for move recovery.
///
/// Inode numbers alone can be recycled. Pairing them with the device and
/// creation time makes that reuse substantially harder to mistake for a
/// rename. Platforms without equivalent metadata return `None`, disabling
/// implicit recovery instead of guessing from path or contents.
#[cfg(unix)]
fn file_marker(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return None;
    }
    let birth = metadata
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "unix:{:x}:{:x}:{}:{:09}",
        metadata.dev(),
        metadata.ino(),
        birth.as_secs(),
        birth.subsec_nanos()
    ))
}

#[cfg(not(unix))]
fn file_marker(_path: &Path) -> Option<String> {
    None
}

fn path_is_missing(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

fn validate_store(store: &PersistedStore, expected_project_id: &str) -> Result<(), ArtifactError> {
    if store.version != STORE_VERSION {
        return Err(ArtifactError::MalformedStore(format!(
            "unsupported version {}",
            store.version
        )));
    }
    if store.project_id != expected_project_id {
        return Err(ArtifactError::CrossProject);
    }
    let mut paths = HashSet::new();
    let mut ids = HashSet::new();
    for record in &store.artifacts {
        if !valid_relative(&record.path) {
            return Err(ArtifactError::MalformedStore(format!(
                "invalid artifact path {}",
                record.path.display()
            )));
        }
        if !valid_artifact_id(record.id.as_str()) {
            return Err(ArtifactError::MalformedStore("invalid artifact id".into()));
        }
        if !paths.insert(record.path.clone()) || !ids.insert(record.id.clone()) {
            return Err(ArtifactError::MalformedStore(
                "duplicate artifact path or id".into(),
            ));
        }
    }
    Ok(())
}

fn valid_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn new_artifact_id() -> String {
    format!("artifact-{:032x}", rand::random::<u128>())
}

fn valid_artifact_id(id: &str) -> bool {
    id.len() == 41
        && id.starts_with("artifact-")
        && id.as_bytes()[9..].iter().all(u8::is_ascii_hexdigit)
}

fn valid_project_id(id: &str) -> bool {
    id.len() == 40
        && id.starts_with("project-")
        && id.as_bytes()[8..].iter().all(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_files::EditorFiles;

    fn setup() -> (tempfile::TempDir, AgentHome, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let home = AgentHome::new(temp.path().join("home"));
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        (temp, home, project)
    }

    #[cfg(unix)]
    #[test]
    fn replaced_project_root_cannot_receive_artifact_or_draft_writes() {
        let (temp, home, project) = setup();
        let store = ArtifactStore::open(&home, &project).unwrap();
        let access = EditorFiles::open(&project).unwrap();
        fs::rename(&project, temp.path().join("moved")).unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("note.md"), "elsewhere").unwrap();
        std::os::unix::fs::symlink(&outside, &project).unwrap();
        let file = EditorFile {
            path: "note.md".into(),
            contents: "elsewhere".into(),
        };
        assert!(store.bind(&file).is_err());
        assert!(!store.store_path().exists());
        assert!(access.create_draft().is_err());
        assert!(!outside.join("Draft.md").exists());
        assert!(access.load("note.md").is_err());
    }

    #[test]
    fn binding_survives_reopen_and_revisions_follow_contents() {
        let (_temp, home, project) = setup();
        fs::write(project.join("note.md"), "one").unwrap();
        let file = EditorFiles::open(&project)
            .unwrap()
            .load("note.md")
            .unwrap();
        let first = ArtifactStore::open(&home, &project)
            .unwrap()
            .bind(&file)
            .unwrap();
        let reopened = ArtifactStore::open(&home, &project)
            .unwrap()
            .bind(&file)
            .unwrap();
        assert_eq!(first.id, reopened.id);
        assert_eq!(
            first.revision.to_string(),
            "sha256:7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed"
        );

        fs::write(project.join("note.md"), "two").unwrap();
        let changed = EditorFiles::open(&project)
            .unwrap()
            .load("note.md")
            .unwrap();
        let changed = ArtifactStore::open(&home, &project)
            .unwrap()
            .bind(&changed)
            .unwrap();
        assert_eq!(first.id, changed.id);
        assert_ne!(first.revision, changed.revision);
    }

    #[test]
    fn explicit_rename_preserves_identity() {
        let (_temp, home, project) = setup();
        fs::write(project.join("old.md"), "text").unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let store = ArtifactStore::open(&home, &project).unwrap();
        let first = store.bind(&files.load("old.md").unwrap()).unwrap();
        fs::rename(project.join("old.md"), project.join("new.md")).unwrap();
        store
            .rename(Path::new("old.md"), Path::new("new.md"))
            .unwrap();
        let renamed = store.bind(&files.load("new.md").unwrap()).unwrap();
        assert_eq!(first.id, renamed.id);
    }

    #[cfg(unix)]
    #[test]
    fn external_rename_recovers_only_the_unambiguous_file_identity() {
        let (_temp, home, project) = setup();
        fs::write(project.join("old.md"), "text").unwrap();
        if file_marker(&project.join("old.md")).is_none() {
            // Some Unix filesystems do not expose creation time. Recovery is
            // intentionally disabled there rather than relying on an inode.
            return;
        }
        let store = ArtifactStore::open(&home, &project).unwrap();
        let files = EditorFiles::open(&project).unwrap();
        let first = store.bind(&files.load("old.md").unwrap()).unwrap();

        fs::rename(project.join("old.md"), project.join("new.md")).unwrap();
        let renamed = store.bind(&files.load("new.md").unwrap()).unwrap();
        assert_eq!(first.id, renamed.id);
    }

    #[cfg(unix)]
    #[test]
    fn external_move_does_not_confuse_copies_hard_links_or_replacements() {
        let (_temp, home, project) = setup();
        let store = ArtifactStore::open(&home, &project).unwrap();
        let files = EditorFiles::open(&project).unwrap();

        fs::write(project.join("copy-source.md"), "same").unwrap();
        let copied_from = store.bind(&files.load("copy-source.md").unwrap()).unwrap();
        fs::copy(project.join("copy-source.md"), project.join("copy.md")).unwrap();
        assert_ne!(
            copied_from.id,
            store.bind(&files.load("copy.md").unwrap()).unwrap().id
        );

        fs::write(project.join("link-source.md"), "same").unwrap();
        let linked_from = store.bind(&files.load("link-source.md").unwrap()).unwrap();
        fs::hard_link(project.join("link-source.md"), project.join("link.md")).unwrap();
        assert_ne!(
            linked_from.id,
            store.bind(&files.load("link.md").unwrap()).unwrap().id
        );

        fs::write(project.join("replaced.md"), "same").unwrap();
        let replaced_from = store.bind(&files.load("replaced.md").unwrap()).unwrap();
        fs::rename(project.join("replaced.md"), project.join("moved.md")).unwrap();
        fs::write(project.join("replaced.md"), "replacement").unwrap();
        assert_ne!(
            replaced_from.id,
            store.bind(&files.load("moved.md").unwrap()).unwrap().id
        );
    }

    #[test]
    fn legacy_records_keep_path_identity_without_implicit_move_recovery() {
        let (_temp, home, project) = setup();
        fs::write(project.join("old.md"), "text").unwrap();
        let store = ArtifactStore::open(&home, &project).unwrap();
        let id = ArtifactId("artifact-00000000000000000000000000000000".into());
        let legacy = serde_json::json!({
            "version": STORE_VERSION,
            "project_id": store.project_id.clone(),
            "artifacts": [{ "path": "old.md", "id": id.clone() }],
        });
        crate::config::write_json_atomic(&store.store_path(), &legacy, true).unwrap();
        fs::rename(project.join("old.md"), project.join("new.md")).unwrap();

        let bound = store
            .bind(&EditorFiles::open(&project).unwrap().load("new.md").unwrap())
            .unwrap();
        assert_ne!(bound.id, id);
    }

    #[test]
    fn moved_project_recovers_its_identity() {
        let (temp, home, project) = setup();
        fs::write(project.join("note.md"), "text").unwrap();
        let first = ArtifactStore::open(&home, &project)
            .unwrap()
            .bind(
                &EditorFiles::open(&project)
                    .unwrap()
                    .load("note.md")
                    .unwrap(),
            )
            .unwrap();
        let moved = temp.path().join("moved");
        fs::rename(&project, &moved).unwrap();
        let second = ArtifactStore::open(&home, &moved)
            .unwrap()
            .bind(&EditorFiles::open(&moved).unwrap().load("note.md").unwrap())
            .unwrap();
        assert_eq!(first.id, second.id);
    }

    #[test]
    fn rejects_traversal_symlinks_malformed_and_cross_project_store() {
        let (_temp, home, project) = setup();
        fs::write(project.join("note.md"), "text").unwrap();
        let store = ArtifactStore::open(&home, &project).unwrap();
        assert!(matches!(
            store.rename(Path::new("../old"), Path::new("note.md")),
            Err(ArtifactError::InvalidPath(_))
        ));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("note.md", project.join("link.md")).unwrap();
            let link = EditorFile {
                path: PathBuf::from("link.md"),
                contents: "text".into(),
            };
            assert!(matches!(store.bind(&link), Err(ArtifactError::Symlink(_))));
        }

        let path = store.store_path();
        fs::write(&path, "{not json").unwrap();
        assert!(matches!(
            store.bind(
                &EditorFiles::open(&project)
                    .unwrap()
                    .load("note.md")
                    .unwrap()
            ),
            Err(ArtifactError::MalformedStore(_))
        ));
        fs::write(&path, r#"{"version":1,"project_id":"project-00000000000000000000000000000000","artifacts":[]}"#).unwrap();
        assert!(matches!(
            store.bind(
                &EditorFiles::open(&project)
                    .unwrap()
                    .load("note.md")
                    .unwrap()
            ),
            Err(ArtifactError::CrossProject)
        ));
    }
}
