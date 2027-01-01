//! Portable on-disk representation of a novel workspace.

#[cfg(unix)]
pub(crate) mod anchored;
#[cfg(windows)]
#[path = "book/anchored_windows.rs"]
pub(crate) mod anchored;
mod project;
mod project_history;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PENDING: &str = ".qt/restore-pending";
const NOVEL_FILE: &str = "novel.json";
const MANUSCRIPT: &str = "manuscript";
const SNAPSHOTS: &str = ".qt/snapshots";
const ALTERNATES: &str = ".qt/alternates";
const NOVELIST_STATE_DIRECTORY: &str = ".qt/novelist";
const STORY_MEMORY_CHECKPOINT: &str = ".qt/novelist/.history-checkpoint.json";
const STORY_STATE_FILES: [&str; 5] = [
    crate::reader::contracts::CONTRACT_FILE,
    crate::reader::threads::FILE,
    crate::story_ledger::FILE,
    ".qt/novelist/story-memory-library.json",
    crate::writer_profile::PROFILE,
];

/// The portable manifest for a book. Prose is kept separately as Markdown.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Book {
    /// Existing projects own individual files, never whole directory trees.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project: bool,
    pub title: String,
    #[serde(default = "default_target")]
    pub target: usize,
    #[serde(default = "default_daily_target")]
    pub daily_target: usize,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub front_matter: String,
    #[serde(default = "default_headings")]
    pub headings: bool,
    pub scenes: Vec<Scene>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            project: false,
            title: String::new(),
            target: 90_000,
            daily_target: 500,
            author: String::new(),
            front_matter: String::new(),
            headings: true,
            scenes: Vec::new(),
        }
    }
}

fn default_headings() -> bool {
    true
}

fn default_target() -> usize {
    90_000
}

fn default_daily_target() -> usize {
    500
}

/// A stable scene identity, independent of its position and source filename.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scene {
    /// An existing project-relative Markdown source. Legacy scenes use their ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub chapter: String,
    #[serde(default)]
    pub pov: String,
    #[serde(default)]
    pub day: i32,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub summary: String,
}

impl Scene {
    pub(crate) fn ensure_publishable(&self) -> Result<()> {
        if self.status.trim().eq_ignore_ascii_case("rejected") {
            bail!(
                "Cannot publish rejected scene `{}`. Review its status first.",
                self.id
            );
        }
        Ok(())
    }

    /// Relative, portable path of this scene's Markdown file.
    pub fn path(&self) -> PathBuf {
        if let Some(file) = &self.file {
            return file.clone();
        }
        let id = if is_valid_id(&self.id) {
            &self.id
        } else {
            "invalid-scene"
        };
        PathBuf::from(MANUSCRIPT).join(format!("{id}.md"))
    }

    pub fn read(&self, root: &Path) -> Result<String> {
        validate_id(&self.id)?;
        let path = self.path();
        project::validate_path(&path)?;
        let path = root.join(path);
        ensure_no_symlink_components(&path)?;
        anyhow::ensure!(
            fs::symlink_metadata(&path)
                .with_context(|| format!("reading {}", path.display()))?
                .is_file(),
            "Expected a regular Markdown file: {}",
            path.display()
        );
        fs::read_to_string(path).with_context(|| format!("reading scene {}", self.id))
    }
}

/// Metadata for a recoverable, complete copy of a book workspace.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub id: String,
    pub label: String,
    pub created_at: String,
}

/// Review bound to a project and the exact snapshot bytes.
#[derive(Clone, Debug)]
pub struct RestorePreview {
    snapshot: Snapshot,
    root: PathBuf,
    digest: [u8; 32],
    live_style_digest: Option<String>,
    live_style_revision: Option<u64>,
    snapshot_style_revision: Option<u64>,
}

impl RestorePreview {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn writer_style_revisions(&self) -> (Option<u64>, Option<u64>) {
        (self.live_style_revision, self.snapshot_style_revision)
    }
}

fn snapshot_digest(root: &Path) -> Result<[u8; 32]> {
    fn visit(
        base: &Path,
        path: &Path,
        hash: &mut Sha256,
        buffer: &mut [u8],
        depth: usize,
    ) -> Result<()> {
        anyhow::ensure!(depth <= 128, "Snapshot directory nesting is too deep");
        ensure_no_symlink_components(path)?;
        let metadata = fs::symlink_metadata(path)?;
        let relative = path.strip_prefix(base)?;
        let name = relative.as_os_str().as_encoded_bytes();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name);
        if metadata.is_dir() {
            hash.update(b"directory");
            let mut entries = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                visit(base, &entry.path(), hash, buffer, depth + 1)?;
            }
        } else {
            anyhow::ensure!(metadata.is_file(), "Snapshot contains a non-regular file");
            hash.update(b"file");
            hash.update(metadata.len().to_le_bytes());
            let mut file = fs::File::open(path)?;
            loop {
                let n = file.read(buffer)?;
                if n == 0 {
                    break;
                }
                hash.update(&buffer[..n]);
            }
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    visit(root, root, &mut hash, &mut vec![0; 65536], 0)?;
    Ok(hash.finalize().into())
}

/// Metadata for an isolated, complete alternate book draft.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Alternate {
    pub id: String,
    pub title: String,
    pub created_at: String,
}

/// Snapshot-only binding between Story Memory records and the exact manuscript
/// revision from which they were made. It is never restored into a live book.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoryMemoryCheckpoint {
    schema: u32,
    manifest: String,
    scenes: String,
    ledger: Option<String>,
    library: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contracts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    threads: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    writer_style: Option<String>,
    notes: Option<String>,
    structure: Option<String>,
}

/// Observable differences between a live book and a snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookComparison {
    pub snapshot_id: String,
    pub metadata_changed: bool,
    pub added_scenes: Vec<String>,
    pub removed_scenes: Vec<String>,
    pub changed_scenes: Vec<String>,
    pub order_changed: bool,
}

impl Book {
    pub fn load(root: &Path) -> Result<Self> {
        ensure_no_symlink_components(&root.join(NOVEL_FILE))?;
        let text = fs::read_to_string(root.join(NOVEL_FILE))
            .with_context(|| format!("reading {}", root.join(NOVEL_FILE).display()))?;
        let book: Self = serde_json::from_str(&text).context("parsing novel.json")?;
        book.validate()?;
        Ok(book)
    }

    /// Creates a portable book layout without replacing an existing manifest.
    pub fn create(root: &Path, title: &str) -> Result<Self> {
        if root.join(NOVEL_FILE).exists() {
            bail!("a novel.json already exists at {}", root.display());
        }
        fs::create_dir_all(root.join(MANUSCRIPT)).context("creating manuscript directory")?;
        for directory in ["bible", "outline", "research", "story"] {
            fs::create_dir_all(root.join(directory))
                .with_context(|| format!("creating {directory}"))?;
        }
        let scene = Scene {
            id: "scene-001".into(),
            title: "Opening".into(),
            status: "Draft".into(),
            ..Scene::default()
        };
        let book = Self {
            title: title.to_owned(),
            scenes: vec![scene.clone()],
            ..Self::default()
        };
        write_if_missing(&root.join("style.md"), b"# Style guide\n\n")?;
        write_if_missing(&root.join("bible/README.md"), b"# Story bible\n\n")?;
        write_if_missing(&root.join("outline/README.md"), b"# Outline\n\n")?;
        write_if_missing(&root.join("research/README.md"), b"# Research\n\n")?;
        write_if_missing(
            &root.join("story/notes.json"),
            crate::starter_notes().as_bytes(),
        )?;
        write_if_missing(&safe_scene_path(root, &scene.id)?, b"")?;
        Self::install_prompts(root)?;
        book.save(root)?;
        Ok(book)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
        let bytes = serde_json::to_vec_pretty(self).context("serializing novel.json")?;
        atomic_write(&root.join(NOVEL_FILE), &bytes)
    }

    pub fn add_scene(&mut self, root: &Path, title: &str) -> Result<()> {
        self.validate()?;
        let id = next_scene_id(root, &self.scenes)?;
        let scene = Scene {
            id,
            title: title.to_owned(),
            status: "Draft".into(),
            ..Scene::default()
        };
        let path = safe_scene_path(root, &scene.id)?;
        fs::create_dir_all(root.join(MANUSCRIPT))?;
        fs::File::create_new(&path)?.sync_all()?;
        sync_directory(&root.join(MANUSCRIPT))?;
        self.scenes.push(scene);
        if let Err(error) = self.save(root) {
            // A replaced manifest may already be visible on a directory
            // sync failure. Keep any referenced or independently edited file.
            self.scenes.pop();
            if let Ok(saved) = Self::load(root)
                && !saved.scenes.iter().any(|s| root.join(s.path()) == path)
                && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 0)
            {
                let _ = fs::remove_file(path);
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn create_snapshot(&self, root: &Path, label: &str) -> Result<Snapshot> {
        with_book_lock(root, |root| {
            anyhow::ensure!(
                Self::pending_restore(root)?.is_none(),
                "Recover the interrupted restore in Versions first"
            );
            self.create_snapshot_locked(root, label)
        })
    }

    pub(crate) fn create_snapshot_locked(&self, root: &Path, label: &str) -> Result<Snapshot> {
        // Snapshot the persisted book rather than allowing a stale in-memory value to
        // overwrite work made by another editor.
        Self::load(root)?;
        let id = unique_id(root.join(SNAPSHOTS), "snapshot")?;
        let snapshot = Snapshot {
            id: id.clone(),
            label: label.to_owned(),
            created_at: timestamp(),
        };
        let destination = root.join(SNAPSHOTS).join(&id);
        capture_history(root, &destination, false, ".snapshot.json", &snapshot)?;
        Ok(snapshot)
    }

    pub fn list_snapshots(root: &Path) -> Result<Vec<Snapshot>> {
        list_records(&root.join(SNAPSHOTS), ".snapshot.json")
    }

    /// Called while the caller holds the book lock.
    pub fn preview_restore(root: &Path, expected: &Snapshot) -> Result<RestorePreview> {
        validate_id(&expected.id)?;
        let root = root.canonicalize()?;
        anyhow::ensure!(
            Self::pending_restore(&root)?.is_none(),
            "Recover the interrupted restore in Versions first"
        );
        let source = root.join(SNAPSHOTS).join(&expected.id);
        let metadata = source.join(".snapshot.json");
        ensure_no_symlink_components(&metadata)?;
        anyhow::ensure!(
            fs::symlink_metadata(&metadata)?.is_file(),
            "Invalid snapshot metadata"
        );
        let stored: Snapshot = serde_json::from_slice(&fs::read(metadata)?)?;
        anyhow::ensure!(&stored == expected, "Snapshot changed since selection");
        let book = Self::load(&source)?;
        for scene in &book.scenes {
            scene.read(&source)?;
        }
        preflight_story_memory_checkpoint(&source, &root)?;
        let digest = snapshot_digest(&source)?;
        let live_style_revision = crate::writer_profile::load(&root)?.map(|p| p.revision);
        let snapshot_style_revision = crate::writer_profile::load(&source)?.map(|p| p.revision);
        let live_style_digest = digest_optional_file(&root, crate::writer_profile::PROFILE)?;
        Ok(RestorePreview {
            snapshot: expected.clone(),
            root,
            digest,
            live_style_digest,
            live_style_revision,
            snapshot_style_revision,
        })
    }

    /// Revalidate and restore under the book lock.
    pub fn restore_reviewed(root: &Path, preview: &RestorePreview) -> Result<Book> {
        with_book_lock(root, |root| {
            let current = Self::preview_restore(root, &preview.snapshot)?;
            anyhow::ensure!(
                current.root == preview.root
                    && current.digest == preview.digest
                    && current.live_style_digest == preview.live_style_digest,
                "Snapshot changed since review"
            );
            Self::restore_snapshot_locked(&current.root, &preview.snapshot.id)
        })
    }

    /// Restores the exact stored book copy. A `before-restore` snapshot is made first.
    pub fn restore_snapshot(root: &Path, snapshot_id: &str) -> Result<Book> {
        with_book_lock(root, |root| {
            anyhow::ensure!(
                Self::pending_restore(root)?.is_none(),
                "Recover the interrupted restore in Versions first"
            );
            Self::restore_snapshot_locked(root, snapshot_id)
        })
    }

    fn restore_snapshot_locked(root: &Path, snapshot_id: &str) -> Result<Book> {
        validate_id(snapshot_id)?;
        let source = root.join(SNAPSHOTS).join(snapshot_id);
        let restored =
            Self::load(&source).with_context(|| format!("loading snapshot {snapshot_id}"))?;
        for scene in &restored.scenes {
            scene.read(&source)?;
        }
        preflight_story_memory_checkpoint(&source, root)?;
        let current = Self::load(root).context("loading book before restore")?;
        let recovery = current.create_snapshot_locked(root, "before-restore")?;
        atomic_write(&root.join(PENDING), recovery.id.as_bytes())?;
        if let Err(restore_error) = restore_book_root(&source, root) {
            let recovery_root = root.join(SNAPSHOTS).join(&recovery.id);
            return match restore_book_root(&recovery_root, root) {
                Ok(()) => {
                    clear_pending(root)?;
                    Err(restore_error.context("restore failed; the prior book was restored"))
                }
                Err(recovery_error) => Err(restore_error.context(format!(
                    "restore failed and automatic recovery from {} also failed: {recovery_error:#}",
                    recovery.id
                ))),
            };
        }
        clear_pending(root)?;
        Self::load(root)
    }

    /// Only the desktop recovery action may change files on reopen. A book
    /// from another machine must never initiate a restore by itself.
    pub fn recover_interrupted_restore(root: &Path) -> Result<()> {
        with_book_lock(root, |root| Self::recover_locked(root, None))
    }

    /// Refuse recovery if another process changed the backup since confirmation.
    pub fn recover_confirmed(root: &Path, expected: &str) -> Result<()> {
        with_book_lock(root, |root| Self::recover_locked(root, Some(expected)))
    }

    fn recover_locked(root: &Path, expected: Option<&str>) -> Result<()> {
        let id = Self::pending_restore(root)?.context("No interrupted restore")?;
        anyhow::ensure!(
            expected.is_none_or(|value| value == id),
            "Recovery backup changed. Refresh versions."
        );
        let backup = root.join(SNAPSHOTS).join(&id);
        let book = Self::load(&backup)?;
        for scene in &book.scenes {
            scene.read(&backup)?;
        }
        preflight_story_memory_checkpoint(&backup, root)?;
        // Preserve any work done in another editor since interruption.
        let live = Self::load(root)?;
        live.create_snapshot_locked(root, "before-recovery")?;
        restore_book_root(&backup, root)?;
        clear_pending(root)
    }

    pub fn pending_restore(root: &Path) -> Result<Option<String>> {
        let path = root.join(PENDING);
        ensure_no_symlink_components(&path)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let id = fs::read_to_string(path)?;
        validate_id(&id)?;
        Ok(Some(id))
    }

    pub(crate) fn snapshot_scene(
        root: &Path,
        version: &Snapshot,
        scene: &str,
    ) -> Result<(String, String)> {
        validate_id(&version.id)?;
        let folder = root.join(SNAPSHOTS).join(&version.id);
        let metadata = folder.join(".snapshot.json");
        ensure_no_symlink_components(&metadata)?;
        anyhow::ensure!(
            metadata.symlink_metadata()?.is_file()
                && serde_json::from_slice::<Snapshot>(&fs::read(metadata)?)? == *version,
            "Snapshot changed. Choose the version again."
        );
        let saved = Self::load(&folder)?;
        let old = saved
            .scenes
            .iter()
            .find(|s| s.id == scene)
            .context("This scene is absent from that version.")?;
        let prose = old.read(&folder)?;
        let revision = crate::writer_profile::digest(&serde_json::to_string(&(
            version,
            old,
            crate::writer_profile::digest(&prose),
        ))?);
        Ok((revision, prose))
    }

    pub fn compare_snapshot(&self, root: &Path, snapshot_id: &str) -> Result<BookComparison> {
        validate_id(snapshot_id)?;
        let snapshot_root = root.join(SNAPSHOTS).join(snapshot_id);
        let saved = Self::load(&snapshot_root)
            .with_context(|| format!("loading snapshot {snapshot_id}"))?;
        let metadata_changed = manifest_without_scenes(self) != manifest_without_scenes(&saved);
        let live: BTreeMap<_, _> = self
            .scenes
            .iter()
            .map(|scene| (scene.id.as_str(), scene))
            .collect();
        let old: BTreeMap<_, _> = saved
            .scenes
            .iter()
            .map(|scene| (scene.id.as_str(), scene))
            .collect();
        let mut result = BookComparison {
            snapshot_id: snapshot_id.into(),
            metadata_changed,
            ..BookComparison::default()
        };
        for id in live.keys() {
            if !old.contains_key(id) {
                result.added_scenes.push((*id).into());
            }
        }
        for id in old.keys() {
            if !live.contains_key(id) {
                result.removed_scenes.push((*id).into());
            }
        }
        for (id, scene) in &live {
            if let Some(previous) = old.get(id)
                && (*scene != *previous || scene.read(root)? != previous.read(&snapshot_root)?)
            {
                result.changed_scenes.push((*id).into());
            }
        }
        let live_order: Vec<_> = self
            .scenes
            .iter()
            .map(|scene| scene.id.as_str())
            .filter(|id| old.contains_key(id))
            .collect();
        let old_order: Vec<_> = saved
            .scenes
            .iter()
            .map(|scene| scene.id.as_str())
            .filter(|id| live.contains_key(id))
            .collect();
        result.order_changed = live_order != old_order;
        Ok(result)
    }

    pub fn create_alternate(&self, root: &Path, title: &str) -> Result<Alternate> {
        with_book_lock(root, |root| {
            anyhow::ensure!(
                Self::pending_restore(root)?.is_none(),
                "Recover the interrupted restore in Versions first"
            );
            self.create_alternate_locked(root, title)
        })
    }

    fn create_alternate_locked(&self, root: &Path, title: &str) -> Result<Alternate> {
        Self::load(root)?;
        let id = unique_id(root.join(ALTERNATES), "alternate")?;
        let alternate = Alternate {
            id: id.clone(),
            title: title.to_owned(),
            created_at: timestamp(),
        };
        let destination = root.join(ALTERNATES).join(&id);
        capture_history(root, &destination, true, ".alternate.json", &alternate)?;
        Ok(alternate)
    }

    pub fn list_alternates(root: &Path) -> Result<Vec<Alternate>> {
        list_records(&root.join(ALTERNATES), ".alternate.json")
    }

    pub fn load_alternate(root: &Path, alternate_id: &str) -> Result<Book> {
        validate_id(alternate_id)?;
        Self::load(&root.join(ALTERNATES).join(alternate_id))
    }

    fn validate(&self) -> Result<()> {
        if self.title.trim().is_empty() {
            bail!("Book title cannot be blank");
        }
        let mut ids = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for scene in &self.scenes {
            validate_id(&scene.id)?;
            let path = scene.path();
            project::validate_path(&path)?;
            anyhow::ensure!(
                paths.insert(path.clone()),
                "Duplicate scene file: {}",
                path.display()
            );
            if !ids.insert(&scene.id) {
                bail!("duplicate scene id: {}", scene.id);
            }
        }
        Ok(())
    }
}

fn manifest_without_scenes(book: &Book) -> String {
    let mut copy = book.clone();
    copy.scenes.clear();
    serde_json::to_string(&copy).expect("book is serializable")
}

fn next_scene_id(root: &Path, scenes: &[Scene]) -> Result<String> {
    let mut number = 1usize;
    loop {
        let id = format!("scene-{number:03}");
        if !scenes.iter().any(|scene| scene.id == id)
            && !safe_scene_path(root, &id)?.try_exists()?
        {
            return Ok(id);
        }
        number += 1;
    }
}

fn validate_id(id: &str) -> Result<()> {
    if !is_valid_id(id) {
        bail!("invalid portable id: {id:?}");
    }
    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn safe_scene_path(root: &Path, id: &str) -> Result<PathBuf> {
    validate_id(id)?;
    let path = root.join(MANUSCRIPT).join(format!("{id}.md"));
    ensure_no_symlink_components(&path)?;
    Ok(path)
}

pub(crate) fn ensure_no_symlink_components(path: &Path) -> Result<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            std::path::Component::RootDir => current.push(component.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                bail!("parent paths are not permitted: {}", path.display())
            }
            std::path::Component::Normal(part) => {
                current.push(part);
                if let Ok(metadata) = fs::symlink_metadata(&current)
                    && metadata.file_type().is_symlink()
                {
                    bail!("refusing symlink path component: {}", current.display());
                }
            }
        }
    }
    Ok(())
}

fn timestamp() -> String {
    Utc::now().to_rfc3339()
}

fn unique_id(parent: PathBuf, prefix: &str) -> Result<String> {
    ensure_no_symlink_components(&parent)?;
    fs::create_dir_all(&parent)?;
    for suffix in 0..1000 {
        let base = format!("{}-{}", prefix, Utc::now().format("%Y%m%d%H%M%S%f"));
        let id = if suffix == 0 {
            base
        } else {
            format!("{base}-{suffix}")
        };
        if !parent.join(&id).exists() {
            return Ok(id);
        }
    }
    bail!("unable to allocate a unique {prefix} id")
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure_no_symlink_components(path)?;
    let parent = path.parent().context("path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    #[cfg(windows)]
    anchored::Parent::open(path)?
        .replace(bytes)
        .with_context(|| format!("writing {}", path.display()))?;
    #[cfg(not(windows))]
    {
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(bytes)?;
        temporary.flush()?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(path)
            .map_err(|error| error.error)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    sync_directory(parent)
}

pub(crate) fn sync_directory(_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(_dir)?.sync_all()?;
    Ok(())
}

fn write_if_missing(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    atomic_write(path, bytes)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    atomic_write(path, &serde_json::to_vec_pretty(value)?)
}

fn list_records<T>(parent: &Path, filename: &str) -> Result<Vec<T>>
where
    T: for<'de> Deserialize<'de>,
{
    ensure_no_symlink_components(parent)?;
    if !parent.exists() {
        return Ok(Vec::new());
    }
    let mut records = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            let path = entry.path().join(filename);
            ensure_no_symlink_components(&path)?;
            if path.is_file() {
                records.push(serde_json::from_slice(&fs::read(path)?)?);
            }
        }
    }
    Ok(records)
}

const BOOK_DIRECTORIES: [&str; 5] = [MANUSCRIPT, "bible", "outline", "research", "story"];

/// Standalone books retain their original managed directories. Files linked
/// outside them are additional individual assets, never a reason to copy a tree.
fn external_scenes(book: &Book) -> impl Iterator<Item = &Path> {
    book.scenes
        .iter()
        .filter_map(|scene| scene.file.as_deref())
        .filter(|path| {
            *path != Path::new("style.md")
                && !BOOK_DIRECTORIES.iter().any(|dir| path.starts_with(dir))
        })
}

fn capture_history(
    source: &Path,
    destination: &Path,
    alternate: bool,
    record: &str,
    value: &impl Serialize,
) -> Result<()> {
    ensure_no_symlink_components(destination)?;
    fs::create_dir(destination)?;
    let result = copy_contents(source, destination, alternate)
        .and_then(|()| write_json(&destination.join(record), value));
    if result.is_err() {
        fs::remove_dir_all(destination).context("cleaning up incomplete history copy")?;
    }
    result
}

fn copy_book_root(source: &Path, destination: &Path, include_prompts: bool) -> Result<()> {
    ensure_no_symlink_components(destination)?;
    if destination.exists() {
        bail!("destination already exists: {}", destination.display());
    }
    fs::create_dir_all(destination)?;
    copy_contents(source, destination, include_prompts)
}

fn copy_contents(source: &Path, destination: &Path, include_prompts: bool) -> Result<()> {
    let book = Book::load(source)?;
    if book.project {
        return project_history::copy(source, destination, &book);
    }
    for file in [NOVEL_FILE, "style.md"] {
        let from = source.join(file);
        if from.exists() {
            copy_file(&from, &destination.join(file))?;
        }
    }
    for directory in BOOK_DIRECTORIES {
        let from = source.join(directory);
        if from.exists() {
            copy_directory(&from, &destination.join(directory))?;
        }
    }
    let recovering = Book::pending_restore(source)?.is_some();
    for relative in external_scenes(&book) {
        let path = source.join(relative);
        ensure_no_symlink_components(&path)?;
        if recovering && !path.try_exists()? {
            continue;
        }
        copy_file(&path, &destination.join(relative))?;
    }
    if include_prompts {
        let from = source.join(".pi/prompts");
        ensure_no_symlink_components(&from)?;
        if from.exists() {
            copy_directory(&from, &destination.join(".pi/prompts"))?;
        }
    }
    copy_story_memory_checkpoint(source, destination)?;
    Ok(())
}

/// Copy only the durable Story Memory records, never unrelated workspace
/// state, and bind them to the exact manifest and scene revisions.
pub(super) fn copy_story_memory_checkpoint(source: &Path, destination: &Path) -> Result<()> {
    let marker = destination.join(NOVELIST_STATE_DIRECTORY);
    ensure_no_symlink_components(&marker)?;
    fs::create_dir_all(&marker)?;
    for file in STORY_STATE_FILES {
        let source_file = source.join(file);
        ensure_no_symlink_components(&source_file)?;
        match fs::symlink_metadata(&source_file) {
            Ok(metadata) => {
                validate_story_memory_metadata(file, &metadata)?;
                if !metadata.is_file() {
                    bail!(
                        "Story Memory checkpoint is not a regular file: {}",
                        source_file.display()
                    );
                }
                let bytes = fs::read(&source_file)?;
                validate_story_memory_file(file, source, &bytes)?;
                atomic_write(&destination.join(file), &bytes)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", source_file.display()));
            }
        }
    }
    // A failed directory swap can leave a scene temporarily missing. Preserve
    // what survived in before-recovery, but never accept a partial restore source.
    let recovering = Book::pending_restore(source)?.is_some();
    let checkpoint = story_memory_checkpoint(source, recovering)?;
    anyhow::ensure!(
        checkpoint == story_memory_checkpoint(destination, recovering)?,
        "Story changed while taking the checkpoint. Retry the snapshot."
    );
    atomic_write(
        &destination.join(STORY_MEMORY_CHECKPOINT),
        &serde_json::to_vec_pretty(&checkpoint)?,
    )?;
    Ok(())
}

/// Verify a checkpoint and its intended targets before any live manuscript
/// asset is touched. A markerless legacy snapshot clears active records; the
/// caller's automatic recovery snapshot retains the newer records for review.
pub(super) fn preflight_story_memory_checkpoint(source: &Path, root: &Path) -> Result<()> {
    story_memory_checkpoint_files(source, root).map(drop)
}

/// Apply a current Story Memory checkpoint. A markerless legacy snapshot clears
/// active records; its recovery snapshot keeps newer records outside the
/// restored story's active context.
pub(super) fn restore_story_memory_checkpoint(source: &Path, root: &Path) -> Result<()> {
    let files = story_memory_checkpoint_files(source, root)?;
    // The enclosing snapshot restore has a pending recovery checkpoint if a
    // later filesystem failure interrupts this short pair of writes/deletions.
    for (target, bytes) in files {
        match bytes {
            Some(bytes) => atomic_write(&target, &bytes)?,
            None if target.try_exists()? => {
                fs::remove_file(&target)?;
                sync_directory(
                    target
                        .parent()
                        .context("Story Memory target has no parent")?,
                )?;
            }
            None => {}
        }
    }
    Ok(())
}

fn story_memory_checkpoint_files(
    source: &Path,
    root: &Path,
) -> Result<Vec<(PathBuf, Option<Vec<u8>>)>> {
    let marker = source.join(NOVELIST_STATE_DIRECTORY);
    ensure_no_symlink_components(&marker)?;
    match fs::symlink_metadata(&marker) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut files = Vec::new();
            for file in STORY_STATE_FILES {
                let target = root.join(file);
                ensure_no_symlink_components(&target)?;
                if target.try_exists()? && !fs::symlink_metadata(&target)?.is_file() {
                    bail!(
                        "refusing to replace non-file Story Memory target: {}",
                        target.display()
                    );
                }
                files.push((target, None));
            }
            return Ok(files);
        }
        Err(error) => return Err(error).with_context(|| format!("reading {}", marker.display())),
        Ok(metadata) if !metadata.is_dir() => {
            bail!(
                "Story Memory checkpoint marker is not a directory: {}",
                marker.display()
            )
        }
        Ok(_) => {}
    }

    let checkpoint_path = source.join(STORY_MEMORY_CHECKPOINT);
    ensure_no_symlink_components(&checkpoint_path)?;
    let metadata = fs::symlink_metadata(&checkpoint_path)
        .with_context(|| "Story Memory checkpoint manifest is missing")?;
    if !metadata.is_file() {
        bail!(
            "Story Memory checkpoint manifest is not a regular file: {}",
            checkpoint_path.display()
        );
    }
    if metadata.len() > 128 * 1024 {
        bail!("Story Memory checkpoint manifest exceeds 128 KiB");
    }
    let checkpoint: StoryMemoryCheckpoint = serde_json::from_slice(&fs::read(&checkpoint_path)?)
        .context("parsing Story Memory checkpoint manifest")?;
    if checkpoint.schema != 1 || checkpoint != story_memory_checkpoint(source, false)? {
        bail!("Story Memory checkpoint does not match this snapshot's manuscript revision");
    }

    let mut files = Vec::new();
    for file in STORY_STATE_FILES {
        let source_file = source.join(file);
        ensure_no_symlink_components(&source_file)?;
        let bytes = match fs::symlink_metadata(&source_file) {
            Ok(metadata) => {
                validate_story_memory_metadata(file, &metadata)?;
                if !metadata.is_file() {
                    bail!(
                        "Story Memory checkpoint is not a regular file: {}",
                        source_file.display()
                    );
                }
                let bytes = fs::read(&source_file)?;
                validate_story_memory_file(file, source, &bytes)?;
                Some(bytes)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", source_file.display()));
            }
        };
        let target = root.join(file);
        ensure_no_symlink_components(&target)?;
        if target.try_exists()? && !fs::symlink_metadata(&target)?.is_file() {
            bail!(
                "refusing to replace non-file Story Memory target: {}",
                target.display()
            );
        }
        files.push((target, bytes));
    }

    Ok(files)
}

fn validate_story_memory_file(file: &str, source: &Path, bytes: &[u8]) -> Result<()> {
    if file == crate::reader::contracts::CONTRACT_FILE {
        crate::reader::contracts::validate_contracts(bytes)
    } else if file == crate::reader::threads::FILE {
        crate::reader::threads::validate_bytes(bytes).context("validating Story threads checkpoint")
    } else if file == crate::story_ledger::FILE {
        crate::story_ledger::validate_bytes(bytes).context("validating Story ledger checkpoint")
    } else if file == crate::writer_profile::PROFILE {
        crate::writer_profile::validate_bytes(bytes)
            .map(drop)
            .context("validating Writer Style checkpoint")
    } else {
        // Loading at the checkpoint root keeps validation (including path and
        // size checks) identical to normal Story Memory use.
        crate::memory_library::load(source)
            .map(drop)
            .context("validating Story Memory library checkpoint")
    }
}

fn validate_story_memory_metadata(file: &str, metadata: &fs::Metadata) -> Result<()> {
    let limit = if file == crate::story_ledger::FILE {
        4 * 1024 * 1024
    } else {
        2 * 1024 * 1024
    };
    if metadata.len() > limit {
        bail!("Story Memory checkpoint exceeds its size limit");
    }
    Ok(())
}

fn story_memory_checkpoint(source: &Path, recovering: bool) -> Result<StoryMemoryCheckpoint> {
    let book = Book::load(source)?;
    // The manifest pins the ordered scene IDs and paths. Hash the ordered
    // revisions into one fixed-width field, even for very large manuscripts.
    let mut revisions = Vec::with_capacity(book.scenes.len());
    for scene in &book.scenes {
        let path = source.join(scene.path());
        ensure_no_symlink_components(&path)?;
        revisions.push(if recovering && !path.try_exists()? {
            None
        } else {
            Some(crate::writer_profile::digest(&scene.read(source)?))
        });
    }
    let scenes = crate::writer_profile::digest(&serde_json::to_string(&revisions)?);
    let state_digest = |file: &str| -> Result<Option<String>> {
        let path = source.join(file);
        ensure_no_symlink_components(&path)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                validate_story_memory_metadata(file, &metadata)?;
                let bytes = fs::read(&path)?;
                validate_story_memory_file(file, source, &bytes)?;
                Ok(Some(crate::writer_profile::digest(std::str::from_utf8(
                    &bytes,
                )?)))
            }
            Ok(_) => bail!(
                "Story Memory checkpoint is not a regular file: {}",
                path.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
        }
    };
    Ok(StoryMemoryCheckpoint {
        schema: 1,
        manifest: crate::writer_profile::digest(&fs::read_to_string(source.join(NOVEL_FILE))?),
        scenes,
        ledger: state_digest(crate::story_ledger::FILE)?,
        contracts: state_digest(crate::reader::contracts::CONTRACT_FILE)?,
        threads: state_digest(crate::reader::threads::FILE)?,
        library: state_digest(".qt/novelist/story-memory-library.json")?,
        writer_style: state_digest(crate::writer_profile::PROFILE)?,
        notes: digest_optional_file(source, "story/notes.json")?,
        structure: digest_optional_file(source, "story/structure.json")?,
    })
}

fn digest_optional_file(root: &Path, file: &str) -> Result<Option<String>> {
    let path = root.join(file);
    ensure_no_symlink_components(&path)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(crate::writer_profile::digest(
            &fs::read_to_string(path)?,
        ))),
        Ok(_) => bail!(
            "checkpoint source is not a regular file: {}",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn copy_directory(source: &Path, destination: &Path) -> Result<()> {
    if fs::symlink_metadata(source)?.file_type().is_symlink() {
        bail!("refusing to copy symlink {}", source.display());
    }
    fs::create_dir_all(destination)?;
    copy_tree(source, destination)
}

fn copy_file(source: &Path, destination: &Path) -> Result<()> {
    if fs::symlink_metadata(source)?.file_type().is_symlink() {
        bail!("refusing to copy symlink {}", source.display());
    }
    if !fs::metadata(source)?.is_file() {
        bail!("expected regular file: {}", source.display());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)?;
    #[cfg(unix)]
    fs::File::open(destination)?.sync_all()?;
    Ok(())
}

fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    for entry in fs::read_dir(source).with_context(|| format!("reading {}", source.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let target = destination.join(&name);
        if kind.is_symlink() {
            bail!("refusing to copy symlink {}", entry.path().display());
        }
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            copy_file(&entry.path(), &target)?;
        }
    }
    sync_directory(destination)
}

/// Serialize cooperating editors on a stable inode, independent of atomic manifest replacements.
pub fn with_book_lock<T>(root: &Path, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let path = root.join(".qt/book.lock");
    ensure_no_symlink_components(&path)?;
    fs::create_dir_all(root.join(".qt"))?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock()
        .context("Another editor is updating this novel. Try again shortly")?;
    work(root)
}

fn clear_pending(root: &Path) -> Result<()> {
    fs::remove_file(root.join(PENDING))?;
    sync_directory(&root.join(".qt"))
}

fn restore_book_root(source: &Path, root: &Path) -> Result<()> {
    let book = Book::load(source)?;
    let live_book = Book::load(root)?;
    if book.project || live_book.project {
        return project_history::restore(source, root, &book);
    }
    // Preflight and stage the whole snapshot before moving any live asset.
    // Rename old trees out of the way on the same volume. Publish the manifest
    // last, so it always exists even if copying fails or the process exits.
    let staging = tempfile::tempdir_in(root.join(".qt"))?;
    let incoming = staging.path().join("incoming");
    let old = staging.path().join("old");
    fs::create_dir(&old)?;
    copy_book_root(source, &incoming, false)?;
    let new_manifest = fs::read(incoming.join(NOVEL_FILE))?;
    preflight_story_memory_checkpoint(source, root)?;
    let mut moved = Vec::new();
    let apply = (|| -> Result<()> {
        let managed = BOOK_DIRECTORIES
            .iter()
            .map(Path::new)
            .chain([Path::new("style.md")]);
        for asset in managed.chain(external_scenes(&book)) {
            let next = incoming.join(asset);
            if !next.try_exists()? {
                continue;
            }
            let live = root.join(asset);
            ensure_no_symlink_components(&live)?;
            let backup = old.join(asset);
            if asset.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(backup.parent().context("Missing backup folder")?)?;
                fs::create_dir_all(live.parent().context("Missing scene folder")?)?;
            }
            if live.try_exists()? {
                if next.is_file()
                    && asset != Path::new("style.md")
                    && !live_book.scenes.iter().any(|s| s.path() == asset)
                {
                    anyhow::ensure!(
                        live.is_file() && fs::read(&live)? == fs::read(&next)?,
                        "Refusing to replace untracked file {}",
                        live.display()
                    );
                    continue;
                }
                fs::rename(&live, &backup)?;
            }
            moved.push(asset);
            fs::rename(next, live)?;
        }
        // Use the original snapshot rather than `incoming`: a legacy snapshot
        // has no marker, whereas staging always has one for current copies.
        restore_story_memory_checkpoint(source, root)?;
        atomic_write(&root.join(NOVEL_FILE), &new_manifest)
    })();
    if let Err(error) = apply {
        for asset in moved.into_iter().rev() {
            let live = root.join(asset);
            let backup = old.join(asset);
            if live.try_exists()? {
                fs::rename(&live, incoming.join(asset))?;
            }
            if backup.try_exists()? {
                fs::rename(&backup, live)?;
            }
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_style_follows_reviewed_history_recovery_and_legacy_for_both_book_modes() -> Result<()>
    {
        use crate::writer_profile::{self, Profile};
        for project in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let book = if project {
                let book = Book {
                    title: "Project".into(),
                    project: true,
                    scenes: vec![Scene {
                        id: "one".into(),
                        file: Some("draft.md".into()),
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                book.save(root)?;
                atomic_write(&root.join("draft.md"), b"draft")?;
                book
            } else {
                Book::create(root, "Managed")?
            };
            let first = writer_profile::save(
                root,
                None,
                Profile {
                    preserve: "Quiet".into(),
                    ..Default::default()
                },
            )?;
            let snapshot = book.create_snapshot(root, "style one")?;
            let alternate = book.create_alternate(root, "independent")?;
            let alternate_root = root.join(ALTERNATES).join(&alternate.id);
            assert_eq!(writer_profile::load(&alternate_root)?, Some(first.clone()));
            let second = writer_profile::save(
                root,
                Some(&first),
                Profile {
                    preserve: "Vivid".into(),
                    ..Default::default()
                },
            )?;
            assert_eq!(writer_profile::load(&alternate_root)?, Some(first.clone()));
            let preview = Book::preview_restore(root, &snapshot)?;
            assert_eq!(preview.writer_style_revisions(), (Some(2), Some(1)));
            let profile_path = root.join(writer_profile::PROFILE);
            let second_bytes = fs::read(&profile_path)?;
            let mut altered = second.clone();
            altered.preserve = "Same revision, different approval".into();
            atomic_write(&profile_path, &serde_json::to_vec(&altered)?)?;
            assert!(Book::restore_reviewed(root, &preview).is_err());
            atomic_write(&profile_path, &second_bytes)?;
            let snapshot_path = root
                .join(SNAPSHOTS)
                .join(&snapshot.id)
                .join(writer_profile::PROFILE);
            let snapshot_bytes = fs::read(&snapshot_path)?;
            atomic_write(&snapshot_path, b"not a profile")?;
            assert!(Book::restore_reviewed(root, &preview).is_err());
            assert_eq!(writer_profile::load(root)?, Some(second.clone()));
            atomic_write(&snapshot_path, &serde_json::to_vec(&altered)?)?;
            assert!(Book::restore_reviewed(root, &preview).is_err());
            atomic_write(&snapshot_path, &snapshot_bytes)?;
            Book::restore_reviewed(root, &preview)?;
            assert_eq!(writer_profile::load(root)?, Some(first.clone()));
            let recovery = Book::list_snapshots(root)?
                .into_iter()
                .find(|s| s.label == "before-restore")
                .unwrap();
            atomic_write(&root.join(PENDING), recovery.id.as_bytes())?;
            Book::recover_confirmed(root, &recovery.id)?;
            assert_eq!(writer_profile::load(root)?, Some(second.clone()));

            // An old schema-1 checkpoint did not include Writer Style.
            let legacy = book.create_snapshot(root, "legacy")?;
            let legacy_root = root.join(SNAPSHOTS).join(&legacy.id);
            fs::remove_file(legacy_root.join(writer_profile::PROFILE))?;
            let marker = legacy_root.join(STORY_MEMORY_CHECKPOINT);
            let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&marker)?)?;
            json.as_object_mut().unwrap().remove("writer_style");
            atomic_write(&marker, &serde_json::to_vec(&json)?)?;
            let legacy_preview = Book::preview_restore(root, &legacy)?;
            assert_eq!(legacy_preview.writer_style_revisions(), (Some(2), None));
            Book::restore_reviewed(root, &legacy_preview)?;
            assert_eq!(writer_profile::load(root)?, None);
            let recovery = Book::list_snapshots(root)?
                .into_iter()
                .filter(|s| s.label == "before-restore")
                .find(|s| {
                    writer_profile::load(&root.join(SNAPSHOTS).join(&s.id))
                        .ok()
                        .flatten()
                        == Some(second.clone())
                });
            assert!(recovery.is_some());
        }
        Ok(())
    }

    #[test]
    fn reviewed_restore_refuses_same_length_snapshot_drift_for_both_book_modes() -> Result<()> {
        for project in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let book = if project {
                let book = Book {
                    title: "Project".into(),
                    project: true,
                    scenes: vec![Scene {
                        id: "one".into(),
                        file: Some("draft.md".into()),
                        ..Scene::default()
                    }],
                    ..Book::default()
                };
                book.save(root)?;
                atomic_write(&root.join("draft.md"), b"first")?;
                book
            } else {
                let mut book = Book::create(root, "Test")?;
                book.add_scene(root, "One")?;
                atomic_write(&root.join(book.scenes[0].path()), b"first")?;
                book
            };
            let snapshot = book.create_snapshot(root, "review")?;
            let preview = Book::preview_restore(root, &snapshot)?;
            with_book_lock(root, |_| {
                assert!(Book::restore_reviewed(root, &preview).is_err());
                Ok(())
            })?;
            assert_eq!(preview.snapshot(), &snapshot);
            let saved = root
                .join(SNAPSHOTS)
                .join(&snapshot.id)
                .join(book.scenes[0].path());
            atomic_write(&saved, b"other")?;
            let count = Book::list_snapshots(root)?.len();
            assert!(Book::restore_reviewed(root, &preview).is_err());
            assert_eq!(book.scenes[0].read(root)?, "first");
            assert_eq!(Book::list_snapshots(root)?.len(), count);
            assert!(Book::pending_restore(root)?.is_none());
            atomic_write(&saved, b"first")?;
            Book::restore_reviewed(root, &preview)?;
            assert_eq!(book.scenes[0].read(root)?, "first");
        }
        Ok(())
    }

    #[test]
    fn create_add_snapshot_compare_and_restore() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut book = Book::create(root, "Test novel").unwrap();
        assert!(root.join("story/notes.json").is_file());
        book.add_scene(root, "Arrival").unwrap();
        let snapshot = book.create_snapshot(root, "first draft").unwrap();
        atomic_write(&root.join("keep.txt"), b"unrelated project file").unwrap();
        atomic_write(&root.join(book.scenes[0].path()), b"Changed prose").unwrap();
        book.scenes[0].summary = "Changed".into();
        let compared = book.compare_snapshot(root, &snapshot.id).unwrap();
        assert_eq!(compared.changed_scenes, vec!["scene-001"]);
        let restored = Book::restore_snapshot(root, &snapshot.id).unwrap();
        assert_eq!(restored, Book::load(root).unwrap());
        assert_eq!(restored.scenes[0].read(root).unwrap(), "");
        assert_eq!(
            fs::read_to_string(root.join("keep.txt")).unwrap(),
            "unrelated project file"
        );
        assert_eq!(Book::list_snapshots(root).unwrap().len(), 2);
    }

    #[test]
    fn interrupted_restore_and_orphan_scene_are_recoverable() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut book = Book::create(root, "River")?;
        fs::write(root.join("manuscript/scene-002.md"), "other work")?;
        book.add_scene(root, "Next")?;
        assert_eq!(book.scenes[1].id, "scene-003");
        let ledger = root.join(crate::story_ledger::FILE);
        atomic_write(&ledger, br#"{"schema":1,"events":[]}"#)?;
        let recovery = book.create_snapshot(root, "before-restore")?;
        atomic_write(&root.join(PENDING), recovery.id.as_bytes())?;
        fs::rename(root.join(MANUSCRIPT), root.join("moved"))?;
        fs::remove_file(&ledger)?;
        assert!(Book::pending_restore(root)?.is_some());
        Book::recover_interrupted_restore(root)?;
        assert!(Book::pending_restore(root)?.is_none());
        assert_eq!(
            fs::read_to_string(root.join("manuscript/scene-002.md"))?,
            "other work"
        );
        assert_eq!(book.scenes[1].read(root)?, "");
        assert_eq!(fs::read(ledger)?, br#"{"schema":1,"events":[]}"#);
        Ok(())
    }

    #[test]
    fn competing_updates_cannot_enter_the_same_transaction() {
        let dir = tempfile::tempdir().unwrap();
        with_book_lock(dir.path(), |root| {
            assert!(with_book_lock(root, |_| Ok(())).is_err());
            Ok(())
        })
        .unwrap();
        with_book_lock(dir.path(), |_| Ok(())).unwrap();
    }

    #[test]
    fn history_requires_exclusive_access_and_cleans_failed_captures() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let book = Book::create(root, "Book")?;
        with_book_lock(root, |_| {
            assert!(book.create_snapshot(root, "busy").is_err());
            assert!(book.create_alternate(root, "busy").is_err());
            Ok(())
        })?;
        let backup = book.create_snapshot(root, "backup")?;
        atomic_write(&root.join(PENDING), backup.id.as_bytes())?;
        assert!(Book::recover_confirmed(root, "other").is_err());
        assert!(Book::restore_snapshot(root, &backup.id).is_err());
        assert!(book.create_alternate(root, "pending").is_err());
        assert_eq!(Book::pending_restore(root)?, Some(backup.id.clone()));
        Book::recover_confirmed(root, &backup.id)?;
        fs::remove_file(root.join(book.scenes[0].path()))?;
        for folder in [SNAPSHOTS, ALTERNATES] {
            let count = || {
                fs::read_dir(root.join(folder))
                    .map(|d| d.count())
                    .unwrap_or_default()
            };
            let before = count();
            assert!(book.create_snapshot(root, "broken").is_err());
            assert!(book.create_alternate(root, "broken").is_err());
            assert_eq!(count(), before);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuse_redirected_history_and_corrupt_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let book = Book::create(root, "Book").unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), root.join(".qt")).unwrap();
        assert!(book.create_snapshot(root, "unsafe").is_err());
        assert!(fs::read_dir(other.path()).unwrap().next().is_none());
        fs::remove_file(root.join(".qt")).unwrap();
        let snapshot = book.create_snapshot(root, "earlier").unwrap();
        fs::write(root.join(book.scenes[0].path()), "new prose").unwrap();
        fs::remove_file(
            root.join(SNAPSHOTS)
                .join(&snapshot.id)
                .join(book.scenes[0].path()),
        )
        .unwrap();
        assert!(Book::restore_snapshot(root, &snapshot.id).is_err());
        assert_eq!(book.scenes[0].read(root).unwrap(), "new prose");
    }

    #[test]
    fn alternates_are_isolated_and_ids_are_safe() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut book = Book::create(root, "Test").unwrap();
        let alternate = book.create_alternate(root, "Risky revision").unwrap();
        book.add_scene(root, "Live only").unwrap();
        assert_eq!(
            Book::load_alternate(root, &alternate.id)
                .unwrap()
                .scenes
                .len(),
            1
        );
        assert!(Book::load_alternate(root, "../escape").is_err());
        assert!(
            root.join(".qt/alternates")
                .join(&alternate.id)
                .join(".pi/prompts")
                .is_dir()
        );
        assert_eq!(Book::list_alternates(root).unwrap(), vec![alternate]);
    }

    #[test]
    fn history_captures_only_story_memory_records_and_restores_empty_checkpoints() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let book = Book::create(root, "Memory")?;
        let ledger = root.join(crate::story_ledger::FILE);
        let library = root.join(".qt/novelist/story-memory-library.json");
        atomic_write(&ledger, br#"{"schema":1,"events":[]}"#)?;
        atomic_write(&library, br#"{"revision":0,"entries":[]}"#)?;
        atomic_write(&root.join(".qt/unrelated.json"), b"keep out")?;

        let snapshot = book.create_snapshot(root, "memory")?;
        let alternate = book.create_alternate(root, "memory fork")?;
        let snapshot_root = root.join(SNAPSHOTS).join(&snapshot.id);
        let alternate_root = root.join(ALTERNATES).join(&alternate.id);
        assert_eq!(
            fs::read(snapshot_root.join(crate::story_ledger::FILE))?,
            br#"{"schema":1,"events":[]}"#
        );
        assert_eq!(
            fs::read(alternate_root.join(".qt/novelist/story-memory-library.json"))?,
            br#"{"revision":0,"entries":[]}"#
        );
        assert!(!snapshot_root.join(".qt/unrelated.json").exists());
        assert!(!alternate_root.join(".qt/unrelated.json").exists());

        fs::remove_file(&ledger)?;
        fs::remove_file(&library)?;
        let empty = book.create_snapshot(root, "empty memory")?;
        atomic_write(&ledger, br#"{"schema":1,"events":[]}"#)?;
        atomic_write(&library, br#"{"revision":0,"entries":[]}"#)?;
        Book::restore_snapshot(root, &empty.id)?;
        assert!(!ledger.exists());
        assert!(!library.exists());
        assert_eq!(fs::read(root.join(".qt/unrelated.json"))?, b"keep out");
        Ok(())
    }

    #[test]
    fn legacy_snapshot_clears_active_story_memory() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let book = Book::create(root, "Legacy")?;
        let snapshot = book.create_snapshot(root, "legacy")?;
        fs::remove_dir_all(
            root.join(SNAPSHOTS)
                .join(&snapshot.id)
                .join(NOVELIST_STATE_DIRECTORY),
        )?;
        let ledger = root.join(crate::story_ledger::FILE);
        atomic_write(&ledger, br#"{"schema":1,"events":[]}"#)?;

        Book::restore_snapshot(root, &snapshot.id)?;
        assert!(!ledger.exists());
        let recovery = Book::list_snapshots(root)?
            .into_iter()
            .find(|entry| entry.label == "before-restore")
            .context("missing recovery snapshot")?;
        assert!(
            root.join(SNAPSHOTS)
                .join(recovery.id)
                .join(crate::story_ledger::FILE)
                .is_file()
        );
        Ok(())
    }

    #[test]
    fn restore_rejects_checkpoint_from_a_different_revision() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let book = Book::create(root, "Bound")?;
        atomic_write(
            &root.join(crate::story_ledger::FILE),
            br#"{"schema":1,"events":[]}"#,
        )?;
        let first = book.create_snapshot(root, "first")?;
        atomic_write(&root.join(book.scenes[0].path()), b"second")?;
        let second = book.create_snapshot(root, "second")?;
        fs::copy(
            root.join(SNAPSHOTS)
                .join(first.id)
                .join(STORY_MEMORY_CHECKPOINT),
            root.join(SNAPSHOTS)
                .join(&second.id)
                .join(STORY_MEMORY_CHECKPOINT),
        )?;
        atomic_write(&root.join(book.scenes[0].path()), b"live")?;
        assert!(Book::restore_snapshot(root, &second.id).is_err());
        assert_eq!(book.scenes[0].read(root)?, "live");
        Ok(())
    }
}
