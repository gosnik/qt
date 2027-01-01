//! Author-approved, source-linked summaries and prose examples.
//!
//! This store is deliberately small and local to a manuscript.  It is not a
//! search index: every retained entry remains tied to saved scene prose so a
//! later context builder can exclude stale or not-yet-revealed material.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    Book,
    book::{atomic_write, ensure_no_symlink_components},
    story_ledger::{DecisionRef, Decisions},
    writer_profile::digest,
};

const FILE: &str = ".qt/novelist/story-memory-library.json";
const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_LABEL: usize = 512;
const MAX_TEXT: usize = 16 * 1024;
const MAX_SOURCES: usize = 128;

/// A project-local, author-approved collection of memory candidates.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub revision: u64,
    #[serde(default)]
    pub entries: Vec<Entry>,
    /// Superseded approvals are visible only to the author.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<PriorEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriorEntry {
    pub replaced_at: u64,
    pub entry: Entry,
}

/// One approved summary or reusable prose example.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionRef>,
    pub kind: Kind,
    pub label: String,
    pub text: String,
    #[serde(default)]
    pub sources: Vec<Anchor>,
    /// The latest scene that may reveal this entry. Empty means no additional
    /// reveal boundary beyond its sources.
    #[serde(default)]
    pub reveal: String,
}

/// The level represented by an approved memory entry.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Scene,
    Chapter,
    Act,
    Novel,
    Example,
}

/// A full-document fingerprint and optional character range in a saved scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub scene: String,
    pub digest: String,
    #[serde(default)]
    pub span: Option<[usize; 2]>,
}

/// Reads the current approved library. Projects without a library have an
/// empty revision-zero library and do not acquire any new manuscript metadata.
pub fn load(root: &Path) -> Result<Library> {
    let path = library_path(root)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure!(
                metadata.file_type().is_file(),
                "Story Memory library must be a regular file"
            );
            ensure!(
                metadata.len() <= MAX_FILE,
                "Story Memory library exceeds 2 MiB"
            );
            let library = serde_json::from_slice(&fs::read(&path)?)
                .with_context(|| "parsing Story Memory library")?;
            validate_shape(&library)?;
            Ok(library)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Library::default()),
        Err(error) => Err(error).context("reading Story Memory library"),
    }
}

/// Atomically publishes a reviewed library if the exact observed revision is
/// still current. New or changed entries are checked against the saved linear
/// manuscript before publication; unchanged records can remain visible for
/// later stale-state review.
pub fn save(root: &Path, expected: &Library, draft: Library) -> Result<Library> {
    commit(root, expected, draft, None)
}

/// Replace one reviewed entry and retain the old approval in the same
/// atomic write. Existing reveal and source scenes cannot be dropped.
pub fn revise(
    root: &Path,
    book: &Book,
    expected: &Library,
    index: usize,
    replacement: Entry,
) -> Result<Library> {
    let mut draft = expected.clone();
    let prior = draft
        .entries
        .get_mut(index)
        .context("Choose an approved library entry.")?;
    ensure!(
        prior.kind == replacement.kind
            && prior.reveal == replacement.reveal
            && prior.sources.len() == replacement.sources.len()
            && prior
                .sources
                .iter()
                .zip(&replacement.sources)
                .all(|(a, b)| a.scene == b.scene
                    && (prior.kind == Kind::Example || a.span == b.span)),
        "Keep the original source scenes and reveal when reconnecting an entry."
    );
    ensure!(
        !expected.entries.contains(&replacement),
        "Choose a changed, distinct library entry."
    );
    *prior = replacement;
    commit(root, expected, draft, Some((book, index)))
}

fn commit(
    root: &Path,
    expected: &Library,
    mut draft: Library,
    replacing: Option<(&Book, usize)>,
) -> Result<Library> {
    crate::with_book_lock(root, |root| {
        let current = load(root)?;
        ensure!(
            current == *expected,
            "Story Memory library changed. Please reload it before saving"
        );
        ensure!(
            current.revision < u64::MAX,
            "Story Memory library has no remaining revision numbers"
        );
        draft.revision = current.revision + 1;
        ensure!(
            current.history == draft.history,
            "Library history is read-only."
        );
        if let Some((_, index)) = replacing {
            draft.history.push(PriorEntry {
                replaced_at: draft.revision,
                entry: current.entries[index].clone(),
            });
        }
        validate_shape(&draft)?;
        ensure!(
            Book::pending_restore(root)?.is_none() && crate::StoryStructure::load(root)?.is_none(),
            "Finish recovery or use the branching reader first."
        );
        let book = Book::load(root)?;
        if let Some((reviewed, _)) = replacing {
            ensure!(
                reviewed == &book,
                "Manuscript changed. Review the replacement again."
            );
        }
        let decisions = if changed_entries(&current, &draft).any(|e| !e.decisions.is_empty())
            || replacing.is_some_and(|(_, i)| !current.entries[i].decisions.is_empty())
        {
            Decisions::at(root, &book, book.scenes.len(), i32::MAX)?
        } else {
            Decisions::default()
        };
        if let Some((_, index)) = replacing {
            let old = &current.entries[index].decisions;
            let new = &draft.entries[index].decisions;
            ensure!(
                new.len() >= old.len()
                    && old
                        .iter()
                        .all(|r| decisions.resolve(r).is_none() || new.contains(r)),
                "Keep current decisions and replace every stale decision."
            );
            Decisions::check_replacement_scope(root, old, new)?;
        }
        for entry in changed_entries(&current, &draft) {
            for dependency in &entry.decisions {
                let decision = decisions
                    .resolve(dependency)
                    .context("Reader decision changed. Reload and review the library draft.")?;
                ensure!(
                    entry.reveal.is_empty()
                        || book
                            .scenes
                            .iter()
                            .position(|s| s.id == entry.reveal)
                            .is_some_and(|i| i >= decision.reveal),
                    "Choose a reveal at or after the dependent reader decision."
                );
            }
            validate_entry_sources(entry, root, &book)?;
        }
        let bytes =
            serde_json::to_vec_pretty(&draft).context("serializing Story Memory library")?;
        ensure!(
            bytes.len() as u64 <= MAX_FILE,
            "Story Memory library exceeds 2 MiB"
        );
        atomic_write(&library_path(root)?, &bytes)?;
        Ok(draft)
    })
}

/// Returns entries whose reveal boundary and every cited source occur at or
/// before `through` in the saved linear scene order.  Stale and future entries
/// are deliberately indistinguishable to callers so restricted state cannot
/// leak through an error message.
pub fn eligible<'a>(
    library: &'a Library,
    root: &Path,
    book: &Book,
    through: usize,
) -> Result<Vec<&'a Entry>> {
    let day = book.scenes.get(through).ok_or_else(ineligible)?.day;
    let decisions = if library.entries.iter().any(|e| !e.decisions.is_empty()) {
        Decisions::at(root, book, through + 1, day)?
    } else {
        Decisions::default()
    };
    eligible_with(library, root, book, through, &decisions)
}

pub(crate) fn eligible_with<'a>(
    library: &'a Library,
    root: &Path,
    book: &Book,
    through: usize,
    decisions: &Decisions,
) -> Result<Vec<&'a Entry>> {
    let prefix = book.scenes.get(..=through).ok_or_else(ineligible)?;
    let valid = source_status(
        library,
        prefix,
        |entry| {
            entry
                .decisions
                .iter()
                .all(|r| decisions.resolve(r).is_some_and(|d| d.reveal <= through))
        },
        |scene| scene.read(root),
    );
    Ok(library
        .entries
        .iter()
        .zip(valid)
        .filter_map(|(entry, ok)| ok.then_some(entry))
        .collect())
}

// Reject entire entries before scheduling reads. Group only references, so
// even a novel-length summary needs at most one scene of prose at a time.
fn source_status(
    library: &Library,
    scenes: &[crate::book::Scene],
    permitted: impl Fn(&Entry) -> bool,
    mut read: impl FnMut(&crate::book::Scene) -> Result<String>,
) -> Vec<bool> {
    let allowed: BTreeSet<_> = scenes.iter().map(|scene| scene.id.as_str()).collect();
    inspect_sources(
        library,
        scenes,
        |entry| {
            permitted(entry)
                && (entry.reveal.is_empty() || allowed.contains(entry.reveal.as_str()))
                && !entry.sources.is_empty()
                && entry
                    .sources
                    .iter()
                    .all(|source| allowed.contains(source.scene.as_str()))
        },
        &mut read,
    )
    .into_iter()
    .map(|drift| drift.is_some_and(|ids| ids.is_empty()))
    .collect()
}

/// Author-only direct source drift, with no prose retained in the result.
pub(crate) fn source_drift(library: &Library, root: &Path, book: &Book) -> Vec<Vec<String>> {
    inspect_sources(library, &book.scenes, |_| true, |scene| scene.read(root))
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect()
}

fn inspect_sources(
    library: &Library,
    scenes: &[crate::book::Scene],
    permitted: impl Fn(&Entry) -> bool,
    mut read: impl FnMut(&crate::book::Scene) -> Result<String>,
) -> Vec<Option<Vec<String>>> {
    let allowed: BTreeMap<_, _> = scenes
        .iter()
        .map(|scene| (scene.id.as_str(), scene))
        .collect();
    let mut checks = BTreeMap::<&str, Vec<(usize, &Anchor)>>::new();
    let mut drift = vec![None; library.entries.len()];
    for (index, entry) in library.entries.iter().enumerate() {
        if !permitted(entry) {
            continue;
        }
        let mut invalid = BTreeSet::new();
        if !entry.reveal.is_empty() && !allowed.contains_key(entry.reveal.as_str()) {
            invalid.insert(entry.reveal.clone());
        }
        for source in &entry.sources {
            if !allowed.contains_key(source.scene.as_str()) {
                invalid.insert(source.scene.clone());
                continue;
            }
            checks
                .entry(&source.scene)
                .or_default()
                .push((index, source));
        }
        drift[index] = Some(invalid);
    }
    for (id, refs) in checks {
        let Ok(text) = read(allowed[id]) else {
            for (index, _) in refs {
                drift[index]
                    .as_mut()
                    .expect("permitted entry")
                    .insert(id.to_owned());
            }
            continue;
        };
        let hash = digest(&text);
        for (index, source) in refs {
            let entry = &library.entries[index];
            let valid = hash == source.digest
                && match (entry.kind, source.span) {
                    (Kind::Example, Some(range)) => {
                        chars(&text, range).as_deref() == Some(entry.text.as_str())
                    }
                    (Kind::Example, None) => false,
                    (_, span) => valid_span(&text, span),
                };
            if !valid {
                drift[index]
                    .as_mut()
                    .expect("permitted entry")
                    .insert(id.to_owned());
            }
        }
    }
    drift
        .into_iter()
        .map(|ids| ids.map(|ids| ids.into_iter().collect()))
        .collect()
}

fn changed_entries<'a>(
    current: &'a Library,
    draft: &'a Library,
) -> impl Iterator<Item = &'a Entry> {
    draft
        .entries
        .iter()
        .filter(|entry| !current.entries.contains(entry))
}

fn validate_shape(library: &Library) -> Result<()> {
    ensure!(
        library.entries.len() <= MAX_ENTRIES,
        "Too many Story Memory entries"
    );
    let mut last = 0;
    for archived in &library.history {
        ensure!(
            last < archived.replaced_at && archived.replaced_at <= library.revision,
            "Invalid library approval history."
        );
        last = archived.replaced_at;
    }
    for entry in library
        .entries
        .iter()
        .chain(library.history.iter().map(|p| &p.entry))
    {
        ensure!(
            entry.decisions.len() <= MAX_SOURCES
                && entry
                    .decisions
                    .iter()
                    .all(|r| r.id > 0 && valid_digest(&r.revision))
                && entry
                    .decisions
                    .iter()
                    .map(|r| r.id)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    == entry.decisions.len(),
            "Invalid reader decision reference"
        );
        ensure!(
            !entry.label.trim().is_empty() && entry.label.len() <= MAX_LABEL,
            "Invalid Story Memory entry label"
        );
        ensure!(
            !entry.text.trim().is_empty() && entry.text.len() <= MAX_TEXT,
            "Invalid Story Memory entry text"
        );
        ensure!(
            !entry.sources.is_empty() && entry.sources.len() <= MAX_SOURCES,
            "Invalid Story Memory entry sources"
        );
        ensure!(
            entry.reveal.len() <= MAX_LABEL,
            "Invalid Story Memory reveal boundary"
        );
        for source in &entry.sources {
            ensure!(
                !source.scene.is_empty()
                    && source.scene.len() <= MAX_LABEL
                    && valid_digest(&source.digest),
                "Invalid Story Memory source anchor"
            );
            ensure!(
                source.span.is_none_or(|[start, end]| start < end),
                "Invalid Story Memory source range"
            );
        }
        ensure!(
            entry.kind != Kind::Example
                || entry.sources.len() == 1 && entry.sources[0].span.is_some(),
            "Story Memory examples require one exact source range"
        );
    }
    Ok(())
}

/// Inspect source changes without applying a current-scene disclosure filter.
pub fn source_issues(root: &Path, book: &Book, expected: &Library) -> Result<Vec<usize>> {
    crate::Reader::with_snapshot_lock(root, || {
        ensure!(
            Book::load(root)? == *book && load(root)? == *expected,
            "Library or manuscript changed. Reload first."
        );
        Ok(
            source_status(expected, &book.scenes, |_| true, |scene| scene.read(root))
                .into_iter()
                .enumerate()
                .filter_map(|(i, ok)| (!ok).then_some(i))
                .collect(),
        )
    })
}

fn validate_entry_sources(entry: &Entry, root: &Path, book: &Book) -> Result<()> {
    for source in &entry.sources {
        let scene = book
            .scenes
            .iter()
            .find(|scene| scene.id == source.scene)
            .ok_or_else(|| anyhow::anyhow!("Story Memory source is not in this manuscript"))?;
        let text = scene.read(root)?;
        ensure!(
            digest(&text) == source.digest && valid_span(&text, source.span),
            "Story Memory source is stale"
        );
        if entry.kind == Kind::Example {
            ensure!(
                chars(&text, source.span.context("Example requires a range")?).as_deref()
                    == Some(entry.text.as_str()),
                "Story Memory example must exactly match its saved source"
            );
        }
    }
    if !entry.reveal.is_empty() {
        ensure!(
            book.scenes.iter().any(|scene| scene.id == entry.reveal),
            "Story Memory reveal is not in this manuscript"
        );
    }
    Ok(())
}

fn chars(text: &str, [start, end]: [usize; 2]) -> Option<String> {
    let part: String = text
        .chars()
        .skip(start)
        .take(end.checked_sub(start)?)
        .collect();
    (part.chars().count() == end - start).then_some(part)
}

fn valid_span(text: &str, span: Option<[usize; 2]>) -> bool {
    span.is_none_or(|span| chars(text, span).is_some())
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn library_path(root: &Path) -> Result<PathBuf> {
    let path = root.join(FILE);
    ensure_no_symlink_components(&path)?;
    Ok(path)
}

fn ineligible() -> anyhow::Error {
    anyhow::anyhow!("Story Memory entry is not eligible")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Result<(tempfile::TempDir, Book)> {
        let root = tempfile::tempdir()?;
        let mut book = Book::create(root.path(), "Memory")?;
        crate::book::atomic_write(&root.path().join(book.scenes[0].path()), b"Opening text.")?;
        book.add_scene(root.path(), "Later")?;
        crate::book::atomic_write(&root.path().join(book.scenes[1].path()), b"Later reveal.")?;
        Ok((root, book))
    }

    fn entry(kind: Kind, scene: &str, text: &str, span: Option<[usize; 2]>) -> Entry {
        Entry {
            decisions: Vec::new(),
            kind,
            label: "Approved".into(),
            text: text.into(),
            sources: vec![Anchor {
                scene: scene.into(),
                digest: digest(if scene == "scene-001" {
                    "Opening text."
                } else {
                    "Later reveal."
                }),
                span,
            }],
            reveal: String::new(),
        }
    }

    #[test]
    fn author_source_drift_reports_missing_reveal_and_source_once() -> Result<()> {
        let (root, book) = setup()?;
        let mut missing = entry(Kind::Scene, "scene-002", "summary", None);
        missing.reveal = "scene-002".into();
        let library = Library {
            entries: vec![missing],
            ..Default::default()
        };
        let mut earlier = book.clone();
        earlier.scenes.pop();
        assert_eq!(
            source_drift(&library, root.path(), &earlier),
            vec![vec!["scene-002"]]
        );
        Ok(())
    }

    #[test]
    fn shared_sources_read_once_after_whole_entry_disclosure() -> Result<()> {
        let (root, book) = setup()?;
        let example = entry(Kind::Example, "scene-001", "Opening", Some([0, 7]));
        let mut incorrect = example.clone();
        incorrect.text = "Ending".into();
        let mut mixed = entry(Kind::Chapter, "scene-002", "Both", None);
        mixed.sources.push(
            entry(Kind::Scene, "scene-001", "First", None)
                .sources
                .remove(0),
        );
        let mut hidden = example.clone();
        hidden.reveal = "scene-002".into();
        let mut denied = example.clone();
        denied.label = "Denied".into();
        let mut lib = Library {
            entries: vec![mixed, hidden, denied],
            ..Default::default()
        };
        let inspect = |library: &Library| {
            let mut reads = Vec::new();
            let valid = source_status(
                library,
                &book.scenes[..1],
                |e| e.label != "Denied",
                |scene| {
                    reads.push(scene.id.clone());
                    scene.read(root.path())
                },
            );
            (valid, reads)
        };
        assert_eq!(inspect(&lib), (vec![false; 3], vec![]));
        lib.entries.extend([
            example,
            incorrect,
            entry(Kind::Scene, "scene-001", "Overview", None),
        ]);
        let (valid, reads) = inspect(&lib);
        assert_eq!(reads, ["scene-001"]);
        assert_eq!(valid, [false, false, false, true, false, true]);
        crate::book::atomic_write(&root.path().join(book.scenes[0].path()), b"Revised.")?;
        assert_eq!(inspect(&lib).0, [false; 6]);
        Ok(())
    }

    #[test]
    fn saves_with_compare_and_swap_and_rejects_stale_source() -> Result<()> {
        let (root, book) = setup()?;
        let first = save(
            root.path(),
            &Library::default(),
            Library {
                entries: vec![entry(Kind::Scene, "scene-001", "Opening summary", None)],
                ..Library::default()
            },
        )?;
        assert_eq!(first.revision, 1);
        assert!(save(root.path(), &Library::default(), Library::default()).is_err());
        crate::book::atomic_write(&root.path().join(book.scenes[0].path()), b"Changed.")?;
        let mut changed = first.clone();
        changed.entries[0].text = "Changed summary".into();
        assert!(save(root.path(), &first, changed).is_err());
        Ok(())
    }

    #[test]
    fn excludes_future_reveals_and_requires_exact_examples() -> Result<()> {
        let (root, book) = setup()?;
        let mut future = entry(Kind::Scene, "scene-001", "Opening summary", None);
        future.reveal = "scene-002".into();
        let example = entry(Kind::Example, "scene-001", "Opening text.", Some([0, 13]));
        let library = save(
            root.path(),
            &Library::default(),
            Library {
                entries: vec![future, example],
                ..Library::default()
            },
        )?;
        assert_eq!(eligible(&library, root.path(), &book, 0)?.len(), 1);
        assert_eq!(eligible(&library, root.path(), &book, 1)?.len(), 2);
        Ok(())
    }
}
