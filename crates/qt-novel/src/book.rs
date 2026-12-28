//! Portable on-disk representation of a novel workspace.

mod project;
mod project_history;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};

const PENDING: &str = ".qt/restore-pending";
const NOVEL_FILE: &str = "novel.json";
const MANUSCRIPT: &str = "manuscript";
const SNAPSHOTS: &str = ".qt/snapshots";
const ALTERNATES: &str = ".qt/alternates";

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

/// Metadata for an isolated, complete alternate book draft.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Alternate {
    pub id: String,
    pub title: String,
    pub created_at: String,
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
        copy_book_root(root, &destination, false)?;
        write_json(&destination.join(".snapshot.json"), &snapshot)?;
        Ok(snapshot)
    }

    pub fn list_snapshots(root: &Path) -> Result<Vec<Snapshot>> {
        list_records(&root.join(SNAPSHOTS), ".snapshot.json")
    }

    /// Restores the exact stored book copy. A `before-restore` snapshot is made first.
    pub fn restore_snapshot(root: &Path, snapshot_id: &str) -> Result<Book> {
        validate_id(snapshot_id)?;
        let source = root.join(SNAPSHOTS).join(snapshot_id);
        let restored =
            Self::load(&source).with_context(|| format!("loading snapshot {snapshot_id}"))?;
        for scene in &restored.scenes {
            scene.read(&source)?;
        }
        let current = Self::load(root).context("loading book before restore")?;
        let recovery = current.create_snapshot(root, "before-restore")?;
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
        let id = Self::pending_restore(root)?.context("No interrupted restore")?;
        let backup = root.join(SNAPSHOTS).join(&id);
        let book = Self::load(&backup)?;
        for scene in &book.scenes {
            scene.read(&backup)?;
        }
        // Preserve any work done in another editor since interruption.
        let live = Self::load(root)?;
        live.create_snapshot(root, "before-recovery")?;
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
        Self::load(root)?;
        let id = unique_id(root.join(ALTERNATES), "alternate")?;
        let alternate = Alternate {
            id: id.clone(),
            title: title.to_owned(),
            created_at: timestamp(),
        };
        let destination = root.join(ALTERNATES).join(&id);
        copy_book_root(root, &destination, true)?;
        write_json(&destination.join(".alternate.json"), &alternate)?;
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
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("writing {}", path.display()))?;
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

fn copy_book_root(source: &Path, destination: &Path, include_prompts: bool) -> Result<()> {
    ensure_no_symlink_components(destination)?;
    if destination.exists() {
        bail!("destination already exists: {}", destination.display());
    }
    fs::create_dir_all(destination)?;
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
    for relative in external_scenes(&book) {
        let path = source.join(relative);
        ensure_no_symlink_components(&path)?;
        copy_file(&path, &destination.join(relative))?;
    }
    if include_prompts {
        let from = source.join(".pi/prompts");
        ensure_no_symlink_components(&from)?;
        if from.exists() {
            copy_directory(&from, &destination.join(".pi/prompts"))?;
        }
    }
    Ok(())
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
        let recovery = book.create_snapshot(root, "before-restore")?;
        atomic_write(&root.join(PENDING), recovery.id.as_bytes())?;
        fs::rename(root.join(MANUSCRIPT), root.join("moved"))?;
        assert!(Book::pending_restore(root)?.is_some());
        Book::recover_interrupted_restore(root)?;
        assert!(Book::pending_restore(root)?.is_none());
        assert_eq!(
            fs::read_to_string(root.join("manuscript/scene-002.md"))?,
            "other work"
        );
        assert_eq!(book.scenes[1].read(root)?, "");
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
}
