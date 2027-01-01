//! Scoped history copies for project-backed books.
//!
//! A project may contain arbitrary material next to the files qt owns.  History
//! therefore copies and restores only the manifest, explicitly linked scene
//! files, and the small set of project metadata files below.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use super::{
    Book, atomic_write, copy_story_memory_checkpoint, ensure_no_symlink_components,
    preflight_story_memory_checkpoint, restore_story_memory_checkpoint, sync_directory,
};

const MANIFEST: &str = "novel.json";
const OPTIONAL_FILES: [&str; 3] = ["style.md", "story/notes.json", "story/structure.json"];

/// Copy qt-owned project state into an already-created empty history directory.
pub(super) fn copy(source: &Path, destination: &Path, book: &Book) -> Result<()> {
    require_project(book)?;
    ensure_empty_directory(destination)?;

    let files = collect(source, book, Book::pending_restore(source)?.is_some())?;
    for (relative, bytes) in files {
        let target = destination.join(relative);
        ensure_no_symlink_components(&target)?;
        atomic_write(&target, &bytes)?;
    }
    copy_story_memory_checkpoint(source, destination)?;
    Ok(())
}

/// Restore qt-owned project state without touching unowned project material.
///
/// The caller supplies the manifest represented by `source`.  The live manifest
/// is loaded here for conflict detection, and the source manifest is written
/// only after every other scoped file has been published.
pub(super) fn restore(source: &Path, root: &Path, book: &Book) -> Result<()> {
    let mut files = collect(source, book, false)?;
    let mut manifest = files
        .remove(Path::new(MANIFEST))
        .context("history copy is missing novel.json")?;
    // A legacy snapshot restored into an existing project must remain scoped:
    // retain its conventional scene paths, but do not reclassify the root as a
    // directory-owned book.
    if !book.project {
        let mut restored_book = book.clone();
        restored_book.project = true;
        manifest = serde_json::to_vec_pretty(&restored_book)?;
    }
    let live = Book::load(root).context("loading live project manifest before restore")?;
    let clear_notes = !files.contains_key(Path::new("story/notes.json"));
    let restore_linear = !files.contains_key(Path::new("story/structure.json"));
    let source_scenes = linked_scene_paths(book);
    let live_scenes = linked_scene_paths(&live);
    preflight_story_memory_checkpoint(source, root)?;
    let notes = root.join("story/notes.json");
    if clear_notes {
        ensure_no_symlink_components(&notes)?;
        if notes.try_exists()? && !fs::symlink_metadata(&notes)?.is_file() {
            bail!(
                "refusing to remove non-file notebook during restore: {}",
                notes.display()
            );
        }
    }

    // Check every destination before changing any file.  An old snapshot may
    // name a path which the current manifest has since relinquished; that file
    // belongs to the project unless it is byte-for-byte the same.
    let mut pending = Vec::new();
    for (relative, bytes) in files {
        let target = root.join(&relative);
        ensure_no_symlink_components(&target)?;
        if target.try_exists()? {
            if !fs::metadata(&target)?.is_file() {
                bail!(
                    "refusing to replace non-file history target: {}",
                    target.display()
                );
            }
            let existing = fs::read(&target)?;
            if source_scenes.contains(&relative)
                && !live_scenes.contains(&relative)
                && existing != bytes
            {
                bail!(
                    "refusing to replace untracked project file during restore: {}",
                    target.display()
                );
            }
            if existing == bytes {
                continue;
            }
        }
        pending.push((target, bytes));
    }

    for (target, bytes) in pending {
        atomic_write(&target, &bytes)?;
    }
    if clear_notes && notes.try_exists()? {
        fs::remove_file(&notes)?;
        sync_directory(notes.parent().context("notebook has no parent")?)?;
    }
    restore_story_memory_checkpoint(source, root)?;
    if restore_linear && crate::StoryStructure::load(root)?.is_some() {
        crate::StoryStructure::default().save(root)?;
    }
    // Publishing this last keeps the live manifest valid if a preceding write
    // fails, and lets a parent restore a recovery copy using the old manifest.
    atomic_write(&root.join(MANIFEST), &manifest)
}

fn require_project(book: &Book) -> Result<()> {
    if !book.project {
        bail!("scoped history is only available for project books");
    }
    Ok(())
}

fn ensure_empty_directory(path: &Path) -> Result<()> {
    ensure_no_symlink_components(path)?;
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("history destination does not exist: {}", path.display()))?;
    if !metadata.is_dir() {
        bail!("history destination is not a directory: {}", path.display());
    }
    if fs::read_dir(path)?.next().transpose()?.is_some() {
        bail!("history destination is not empty: {}", path.display());
    }
    Ok(())
}

fn collect(source: &Path, book: &Book, recovering: bool) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    insert_file(&mut files, source, Path::new(MANIFEST))?;
    for scene in &book.scenes {
        let path = scene.path();
        if recovering {
            let absolute = source.join(&path);
            ensure_no_symlink_components(&absolute)?;
            if !absolute.try_exists()? {
                continue;
            }
        }
        // Scene::read owns the manifest-specific validation of scene paths.
        insert_bytes(&mut files, path, scene.read(source)?.into_bytes())?;
    }
    for file in OPTIONAL_FILES {
        let path = Path::new(file);
        let full = source.join(path);
        ensure_no_symlink_components(&full)?;
        if full.try_exists()? {
            insert_file(&mut files, source, path)?;
        }
    }
    Ok(files)
}

fn linked_scene_paths(book: &Book) -> BTreeSet<PathBuf> {
    book.scenes.iter().map(|scene| scene.path()).collect()
}

fn insert_file(files: &mut BTreeMap<PathBuf, Vec<u8>>, root: &Path, relative: &Path) -> Result<()> {
    let path = root.join(relative);
    ensure_no_symlink_components(&path)?;
    let metadata =
        fs::metadata(&path).with_context(|| format!("reading history file {}", path.display()))?;
    if !metadata.is_file() {
        bail!("expected regular history file: {}", path.display());
    }
    insert_bytes(files, relative.to_owned(), fs::read(path)?)
}

fn insert_bytes(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    relative: PathBuf,
    bytes: Vec<u8>,
) -> Result<()> {
    if let Some(previous) = files.insert(relative.clone(), bytes.clone())
        && previous != bytes
    {
        bail!(
            "history paths resolve to different content: {}",
            relative.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Scene;

    fn project_book() -> Book {
        Book {
            title: "Project".into(),
            project: true,
            scenes: vec![
                Scene {
                    id: "one".into(),
                    file: Some(PathBuf::from("drafts/act-1/opening.md")),
                    ..Scene::default()
                },
                Scene {
                    id: "two".into(),
                    ..Scene::default()
                },
            ],
            ..Book::default()
        }
    }

    #[test]
    fn copy_is_scoped_to_linked_files_and_supports_nested_paths() -> Result<()> {
        let source = tempfile::tempdir()?;
        let snapshot = tempfile::tempdir()?;
        let book = project_book();
        book.save(source.path())?;
        atomic_write(&source.path().join(book.scenes[0].path()), b"opening")?;
        atomic_write(&source.path().join(book.scenes[1].path()), b"conventional")?;
        atomic_write(&source.path().join("story/notes.json"), b"{}")?;
        atomic_write(&source.path().join("unrelated/private.md"), b"keep out")?;

        copy(source.path(), snapshot.path(), &book)?;

        assert_eq!(
            fs::read(snapshot.path().join("drafts/act-1/opening.md"))?,
            b"opening"
        );
        assert_eq!(
            fs::read(snapshot.path().join("manuscript/two.md"))?,
            b"conventional"
        );
        assert!(snapshot.path().join("story/notes.json").is_file());
        assert!(!snapshot.path().join("unrelated/private.md").exists());
        Ok(())
    }

    #[test]
    fn restore_keeps_unrelated_files_and_rejects_reused_untracked_path() -> Result<()> {
        let source = tempfile::tempdir()?;
        let root = tempfile::tempdir()?;
        let old = project_book();
        old.save(source.path())?;
        atomic_write(&source.path().join(old.scenes[0].path()), b"snapshot")?;
        atomic_write(&source.path().join(old.scenes[1].path()), b"conventional")?;

        let mut live = project_book();
        live.scenes.clear();
        live.save(root.path())?;
        atomic_write(&root.path().join("drafts/act-1/opening.md"), b"unrelated")?;
        atomic_write(&root.path().join("unrelated.txt"), b"preserve")?;
        assert!(restore(source.path(), root.path(), &old).is_err());
        assert_eq!(fs::read(root.path().join("unrelated.txt"))?, b"preserve");

        atomic_write(&root.path().join("drafts/act-1/opening.md"), b"snapshot")?;
        restore(source.path(), root.path(), &old)?;
        assert_eq!(fs::read(root.path().join("unrelated.txt"))?, b"preserve");
        assert_eq!(Book::load(root.path())?, old);
        Ok(())
    }

    #[test]
    fn restore_without_notebook_removes_later_qt_notebook_only() -> Result<()> {
        let source = tempfile::tempdir()?;
        let snapshot = tempfile::tempdir()?;
        let root = tempfile::tempdir()?;
        let book = project_book();
        book.save(source.path())?;
        atomic_write(&source.path().join(book.scenes[0].path()), b"opening")?;
        atomic_write(&source.path().join(book.scenes[1].path()), b"conventional")?;
        copy(source.path(), snapshot.path(), &book)?;

        book.save(root.path())?;
        atomic_write(&root.path().join(book.scenes[0].path()), b"opening")?;
        atomic_write(&root.path().join(book.scenes[1].path()), b"conventional")?;
        atomic_write(&root.path().join("story/notes.json"), b"later notebook")?;
        atomic_write(&root.path().join("unrelated/keep.md"), b"keep")?;

        restore(snapshot.path(), root.path(), &book)?;
        assert!(!root.path().join("story/notes.json").exists());
        assert_eq!(fs::read(root.path().join("unrelated/keep.md"))?, b"keep");
        Ok(())
    }

    #[test]
    fn project_history_checkpoints_and_restores_only_story_memory_files() -> Result<()> {
        let source = tempfile::tempdir()?;
        let snapshot = tempfile::tempdir()?;
        let root = tempfile::tempdir()?;
        let book = project_book();
        book.save(source.path())?;
        atomic_write(&source.path().join(book.scenes[0].path()), b"opening")?;
        atomic_write(&source.path().join(book.scenes[1].path()), b"conventional")?;
        atomic_write(
            &source.path().join(crate::story_ledger::FILE),
            br#"{"schema":1,"events":[]}"#,
        )?;
        atomic_write(
            &source.path().join(".qt/novelist/story-memory-library.json"),
            br#"{"revision":0,"entries":[]}"#,
        )?;
        atomic_write(&source.path().join(".qt/other/state.json"), b"unowned")?;

        copy(source.path(), snapshot.path(), &book)?;
        assert!(snapshot.path().join(crate::story_ledger::FILE).is_file());
        assert!(
            snapshot
                .path()
                .join(".qt/novelist/story-memory-library.json")
                .is_file()
        );
        assert!(!snapshot.path().join(".qt/other/state.json").exists());

        book.save(root.path())?;
        atomic_write(&root.path().join(book.scenes[0].path()), b"opening")?;
        atomic_write(&root.path().join(book.scenes[1].path()), b"conventional")?;
        atomic_write(
            &root.path().join(crate::story_ledger::FILE),
            b"not a ledger",
        )?;
        restore(snapshot.path(), root.path(), &book)?;
        assert_eq!(
            fs::read(root.path().join(crate::story_ledger::FILE))?,
            br#"{"schema":1,"events":[]}"#
        );

        fs::remove_file(root.path().join(crate::story_ledger::FILE))?;
        fs::remove_file(root.path().join(".qt/novelist/story-memory-library.json"))?;
        let empty = tempfile::tempdir()?;
        copy(root.path(), empty.path(), &book)?;
        atomic_write(
            &root.path().join(crate::story_ledger::FILE),
            br#"{"schema":1,"events":[]}"#,
        )?;
        atomic_write(
            &root.path().join(".qt/novelist/story-memory-library.json"),
            br#"{"revision":0,"entries":[]}"#,
        )?;
        restore(empty.path(), root.path(), &book)?;
        assert!(!root.path().join(crate::story_ledger::FILE).exists());
        assert!(
            !root
                .path()
                .join(".qt/novelist/story-memory-library.json")
                .exists()
        );
        Ok(())
    }
}
