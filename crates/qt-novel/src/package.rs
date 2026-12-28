//! The deliberately small, reader-only interchange format for a published story.
//!
//! A package directory contains `reader-package.json` and one Markdown file per scene under
//! `manuscript/`.  It never copies a novel workspace wholesale: planning data, scene status and
//! summaries, reader routes, and `.qt` state are author/editor concerns rather than reader data.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Book, Scene, StoryStructure, book::ensure_no_symlink_components};

mod bible;
pub use bible::*;
mod compare;
pub use compare::compare_reader_packages;
mod feedback;
pub use feedback::*;
mod formats;
pub use formats::*;

/// The filename containing the versioned reader-package manifest.
pub const READER_PACKAGE_FILE: &str = "reader-package.json";
/// The filename containing the deterministic revision identifier for an exported package.
pub const READER_PACKAGE_REVISION_FILE: &str = "revision.txt";
const MANUSCRIPT_DIR: &str = "manuscript";
/// The reader-package schema written and accepted by this version of qt.
pub const READER_PACKAGE_SCHEMA: u32 = 3;
type Discoveries = BTreeMap<String, BTreeSet<String>>;

/// A portable reader package. Markdown remains in `manuscript/<scene-id>.md`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReaderPackage {
    pub schema: u32,
    pub story_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    pub scenes: Vec<ReaderScene>,
    pub entry: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub discoveries: Discoveries,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Vec<ReaderChoice>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub endings: BTreeSet<String>,
}

/// The reader-visible identity and title of one scene.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReaderScene {
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// Loaded from the corresponding Markdown file; never embedded in the JSON manifest.
    #[serde(skip)]
    pub markdown: String,
}

/// A labelled route available to a reader.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReaderChoice {
    pub label: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requires: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "crate::ChoiceRules::is_empty")]
    pub rules: crate::ChoiceRules,
}

impl ReaderPackage {
    /// Checks this package's schema, scene IDs, and complete graph references.
    pub fn validate(&self) -> Result<()> {
        validate_reader_package(self)
    }

    /// Returns the lowercase SHA-256 identity of every public reader field and scene Markdown.
    ///
    /// The manifest deliberately omits Markdown, so the revision representation includes it
    /// explicitly without adding an identity field to any reader-package schema.
    pub fn revision_id(&self) -> String {
        let public = ReaderPackageRevision {
            schema: self.schema,
            story_id: &self.story_id,
            title: &self.title,
            author: &self.author,
            scenes: self
                .scenes
                .iter()
                .map(|scene| ReaderSceneRevision {
                    id: &scene.id,
                    title: &scene.title,
                    markdown: &scene.markdown,
                })
                .collect(),
            entry: &self.entry,
            discoveries: &self.discoveries,
            choices: &self.choices,
            endings: &self.endings,
        };
        let bytes = serde_json::to_vec(&public)
            .expect("reader package revision fields must serialize to JSON");
        format!("{:x}", Sha256::digest(bytes))
    }
}

/// Canonical public representation hashed by [`ReaderPackage::revision_id`].
/// This stays separate from the manifest so Markdown remains external and the schema unchanged.
#[derive(Serialize)]
struct ReaderPackageRevision<'a> {
    schema: u32,
    story_id: &'a str,
    title: &'a str,
    author: &'a str,
    scenes: Vec<ReaderSceneRevision<'a>>,
    entry: &'a str,
    discoveries: &'a Discoveries,
    choices: &'a BTreeMap<String, Vec<ReaderChoice>>,
    endings: &'a BTreeSet<String>,
}

#[derive(Serialize)]
struct ReaderSceneRevision<'a> {
    id: &'a str,
    title: &'a str,
    markdown: &'a str,
}

/// Loads a package directory and its Markdown, rejecting malformed manifests and unsafe paths.
pub fn load_reader_package(root: &Path) -> Result<ReaderPackage> {
    ensure_no_symlink_components(root)?;
    let manifest = root.join(READER_PACKAGE_FILE);
    ensure_no_symlink_components(&manifest)?;
    let metadata = fs::symlink_metadata(&manifest)
        .with_context(|| format!("inspecting {}", manifest.display()))?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "{} must be a regular file",
        manifest.display()
    );
    let mut package: ReaderPackage = serde_json::from_slice(&fs::read(&manifest)?)
        .with_context(|| format!("parsing {}", manifest.display()))?;
    package.validate()?;
    for scene in &mut package.scenes {
        let path = scene_path(root, &scene.id)?;
        ensure_regular_file(&path)?;
        scene.markdown = fs::read_to_string(&path)
            .with_context(|| format!("reading reader scene {}", scene.id))?;
    }
    Ok(package)
}

/// Validates a decoded reader package without accessing its Markdown files.
pub fn validate_reader_package(package: &ReaderPackage) -> Result<()> {
    ensure!(
        (1..=READER_PACKAGE_SCHEMA).contains(&package.schema),
        "unsupported reader package schema {}",
        package.schema
    );
    validate_id(&package.story_id).context("invalid story id")?;
    ensure!(
        !package.title.trim().is_empty(),
        "reader package title cannot be blank"
    );
    let mut ids = BTreeSet::new();
    for scene in &package.scenes {
        validate_id(&scene.id).with_context(|| format!("invalid scene id {:?}", scene.id))?;
        ensure!(
            ids.insert(scene.id.clone()),
            "duplicate reader scene id `{}`",
            scene.id
        );
    }
    ensure!(!ids.is_empty(), "reader package has no scenes");
    ensure!(
        package.schema >= 2 || !has_rules(&package.discoveries, &package.choices),
        "Conditional choices require reader package schema 2"
    );
    ensure!(
        package.schema >= 3
            || package
                .choices
                .values()
                .flatten()
                .all(|c| c.rules.is_empty()),
        "Consequences and relationships require reader package schema 3"
    );
    for (id, flags) in &package.discoveries {
        ensure!(ids.contains(id), "Discovery scene `{id}` is missing");
        for flag in flags {
            validate_id(flag).context("invalid discovery")?;
        }
    }
    validate_graph(&ids, &package.entry, &package.choices, &package.endings)
}

fn has_rules(discoveries: &Discoveries, choices: &BTreeMap<String, Vec<ReaderChoice>>) -> bool {
    !discoveries.is_empty() || choices.values().flatten().any(|c| !c.requires.is_empty())
}

fn validate_graph(
    ids: &BTreeSet<String>,
    entry: &str,
    choices: &BTreeMap<String, Vec<ReaderChoice>>,
    endings: &BTreeSet<String>,
) -> Result<()> {
    ensure!(ids.contains(entry), "entry targets unknown scene `{entry}`");
    for (source, choices) in choices {
        ensure!(
            ids.contains(source),
            "choice source `{source}` is not a scene"
        );
        ensure!(
            !endings.contains(source) || choices.is_empty(),
            "ending `{source}` has outgoing choices"
        );
        let mut labels = BTreeSet::new();
        for choice in choices {
            choice.rules.validate(&choice.requires)?;
            for flag in &choice.requires {
                validate_id(flag).context("invalid requirement")?;
            }
            ensure!(
                !choice.label.trim().is_empty(),
                "choice name cannot be empty"
            );
            ensure!(
                labels.insert(&choice.label),
                "duplicate choice `{}` from `{source}`",
                choice.label
            );
            ensure!(
                ids.contains(&choice.to),
                "choice `{}` from `{source}` targets unknown scene `{}`",
                choice.label,
                choice.to
            );
        }
    }
    for ending in endings {
        ensure!(
            ids.contains(ending),
            "ending targets unknown scene `{ending}`"
        );
    }
    Ok(())
}

/// Exports a new reader-only package directory. `destination` must not already exist.
///
/// The caller holds [`crate::with_book_lock`] so the manifest, graph and prose form one saved
/// snapshot. A scene marked `Rejected` is refused instead of silently publishing a draft.
pub fn export_reader_package(root: &Path, story_id: &str, destination: &Path) -> Result<()> {
    let package = package_from_book(root, story_id)?;
    package.validate()?;

    ensure_no_symlink_components(destination)?;
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .context("reader package destination must have a parent directory")?;
    ensure_no_symlink_components(parent)?;
    fs::create_dir(destination)
        .with_context(|| format!("creating reader package {}", destination.display()))?;
    let manuscript = destination.join(MANUSCRIPT_DIR);
    fs::create_dir(&manuscript)?;

    write_new(
        &destination.join(READER_PACKAGE_FILE),
        &serde_json::to_vec_pretty(&package).context("serializing reader package")?,
    )?;
    for scene in &package.scenes {
        write_new(
            &scene_path(destination, &scene.id)?,
            scene.markdown.as_bytes(),
        )?;
    }
    write_new(
        &destination.join(READER_PACKAGE_REVISION_FILE),
        format!("{}\n", package.revision_id()).as_bytes(),
    )?;
    crate::book::sync_directory(&manuscript)?;
    crate::book::sync_directory(destination)?;
    Ok(())
}

fn package_from_book(root: &Path, story_id: &str) -> Result<ReaderPackage> {
    validate_id(story_id).context("invalid story id")?;
    ensure!(
        Book::pending_restore(root)?.is_none(),
        "finish restoring the novel before exporting"
    );
    let book = Book::load(root)?;
    ensure!(
        !book.scenes.is_empty(),
        "cannot export a book with no scenes"
    );
    for scene in &book.scenes {
        scene.ensure_publishable()?;
    }

    let graph = match StoryStructure::load(root)? {
        Some(structure) => graph_from_structure(&structure)?,
        None => linear_graph(&book)?,
    };
    let scenes = book
        .scenes
        .iter()
        .map(|scene| {
            Ok(ReaderScene {
                id: scene.id.clone(),
                title: scene.title.clone(),
                markdown: read_source_scene(root, scene)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ReaderPackage {
        schema: if graph
            .choices
            .values()
            .flatten()
            .any(|c| !c.rules.is_empty())
        {
            READER_PACKAGE_SCHEMA
        } else if has_rules(&graph.discoveries, &graph.choices) {
            2
        } else {
            1
        },
        discoveries: graph.discoveries,
        story_id: story_id.to_owned(),
        title: book.title,
        author: book.author,
        scenes,
        entry: graph.entry,
        choices: graph.choices,
        endings: graph.endings,
    })
}

struct ReaderGraph {
    discoveries: Discoveries,
    entry: String,
    choices: BTreeMap<String, Vec<ReaderChoice>>,
    endings: BTreeSet<String>,
}

fn graph_from_structure(structure: &StoryStructure) -> Result<ReaderGraph> {
    let entry = structure
        .entry
        .clone()
        .context("branching story has no entry scene")?;
    let choices = structure
        .choices
        .iter()
        .map(|(source, choices)| {
            (
                source.clone(),
                choices
                    .iter()
                    .map(|choice| ReaderChoice {
                        requires: choice.requires.clone(),
                        rules: choice.rules.clone(),
                        label: choice.label.clone(),
                        to: choice.to.clone(),
                    })
                    .collect(),
            )
        })
        .collect();
    Ok(ReaderGraph {
        discoveries: structure.discoveries.clone(),
        entry,
        choices,
        endings: structure.endings.clone(),
    })
}

fn linear_graph(book: &Book) -> Result<ReaderGraph> {
    let first = book
        .scenes
        .first()
        .context("cannot export a book with no scenes")?;
    let mut choices = BTreeMap::new();
    for pair in book.scenes.windows(2) {
        choices.insert(
            pair[0].id.clone(),
            vec![ReaderChoice {
                requires: Default::default(),
                rules: Default::default(),
                label: "Continue".into(),
                to: pair[1].id.clone(),
            }],
        );
    }
    let last = book
        .scenes
        .last()
        .context("cannot export a book with no scenes")?
        .id
        .clone();
    Ok(ReaderGraph {
        discoveries: Default::default(),
        entry: first.id.clone(),
        choices,
        endings: BTreeSet::from([last]),
    })
}

fn read_source_scene(root: &Path, scene: &Scene) -> Result<String> {
    let path = root.join(scene.path());
    ensure_no_symlink_components(&path)?;
    ensure_regular_file(&path)?;
    fs::read_to_string(&path).with_context(|| format!("reading scene {}", scene.id))
}

fn ensure_regular_file(path: &Path) -> Result<()> {
    let metadata =
        fs::symlink_metadata(path).with_context(|| format!("inspecting {}", path.display()))?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "{} must be a regular file",
        path.display()
    );
    Ok(())
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        bail!("must use 1–128 ASCII letters, digits, hyphens, or underscores")
    }
    Ok(())
}

fn scene_path(root: &Path, id: &str) -> Result<PathBuf> {
    validate_id(id)?;
    let path = root.join(MANUSCRIPT_DIR).join(format!("{id}.md"));
    ensure_no_symlink_components(&path)?;
    Ok(path)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure_no_symlink_components(path)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use serde_json::{Value, json};

    fn book(root: &Path) -> Book {
        let mut book = Book::create(root, "The Locked Room").unwrap();
        book.author = "A. Author".into();
        book.front_matter = "private front matter".into();
        book.add_scene(root, "Left").unwrap();
        book.add_scene(root, "Right").unwrap();
        for scene in &book.scenes {
            fs::write(
                root.join(scene.path()),
                format!("# {}\n\nProse", scene.title),
            )
            .unwrap();
        }
        book
    }

    #[test]
    fn branching_export_round_trips_only_reader_fields() -> Result<()> {
        let source = tempfile::tempdir()?;
        let book = book(source.path());
        let ids: Vec<_> = book.scenes.iter().map(|scene| scene.id.clone()).collect();
        let mut graph = StoryStructure::default();
        graph.set_entry(&ids[0]);
        graph.add_choice(&ids[0], "Take the left door", &ids[1])?;
        graph.add_choice(&ids[0], "Take the right door", &ids[2])?;
        graph.toggle_ending(&ids[1])?;
        graph.toggle_ending(&ids[2])?;
        graph.choices.get_mut(&ids[0]).unwrap()[0]
            .extra
            .insert("editor_secret".into(), json!(true));
        graph.extra.insert("editor_secret".into(), json!(true));
        graph.save(source.path())?;
        fs::write(source.path().join("story/notes.json"), "author notes")?;
        fs::write(source.path().join("research/private.md"), "research")?;

        let destination = source.path().join("published-reader");
        export_reader_package(source.path(), "locked-room", &destination)?;
        let loaded = load_reader_package(&destination)?;
        assert_eq!(loaded.story_id, "locked-room");
        assert_eq!(loaded.entry, ids[0]);
        assert_eq!(loaded.choices[&ids[0]][1].to, ids[2]);
        assert_eq!(loaded.scenes[1].markdown, "# Left\n\nProse");
        let manifest = fs::read_to_string(destination.join(READER_PACKAGE_FILE))?;
        let revision = fs::read_to_string(destination.join(READER_PACKAGE_REVISION_FILE))?;
        assert_eq!(revision, format!("{}\n", loaded.revision_id()));
        assert!(!manifest.contains("editor_secret"));
        assert!(!manifest.contains("front_matter"));
        assert!(!manifest.contains("status"));
        assert!(!destination.join("story").exists());
        assert!(!destination.join("research").exists());
        Ok(())
    }

    #[test]
    fn revision_id_is_deterministic_and_includes_markdown() -> Result<()> {
        let package = ReaderPackage {
            schema: 1,
            story_id: "story".into(),
            title: "Story".into(),
            author: "Author".into(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: "Start".into(),
                markdown: "First version".into(),
            }],
            entry: "start".into(),
            discoveries: Default::default(),
            choices: Default::default(),
            endings: BTreeSet::from(["start".into()]),
        };
        let revision = package.revision_id();
        assert_eq!(revision.len(), 64);
        assert!(
            revision
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        );
        assert_eq!(revision, package.revision_id());

        let mut edited = package.clone();
        edited.scenes[0].markdown = "Second version".into();
        assert_ne!(revision, edited.revision_id());
        Ok(())
    }

    #[test]
    fn loading_recomputes_revision_after_package_edits() -> Result<()> {
        let root = tempfile::tempdir()?;
        let package = ReaderPackage {
            schema: 1,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: "Start".into(),
                markdown: "Before".into(),
            }],
            entry: "start".into(),
            discoveries: Default::default(),
            choices: Default::default(),
            endings: BTreeSet::from(["start".into()]),
        };
        fs::create_dir(root.path().join(MANUSCRIPT_DIR))?;
        fs::write(
            root.path().join(READER_PACKAGE_FILE),
            serde_json::to_vec(&package)?,
        )?;
        fs::write(root.path().join(MANUSCRIPT_DIR).join("start.md"), "Before")?;
        fs::write(root.path().join(READER_PACKAGE_REVISION_FILE), "stale\n")?;
        let before = load_reader_package(root.path())?.revision_id();

        fs::write(root.path().join(MANUSCRIPT_DIR).join("start.md"), "After")?;
        let after = load_reader_package(root.path())?.revision_id();
        assert_ne!(before, after);
        Ok(())
    }

    #[test]
    fn malformed_graph_is_refused_on_export_and_load() -> Result<()> {
        let source = tempfile::tempdir()?;
        let book = book(source.path());
        let mut graph = StoryStructure::default();
        graph.set_entry(&book.scenes[0].id);
        graph.add_choice(&book.scenes[0].id, "Broken", "missing")?;
        graph.save(source.path())?;
        let error =
            export_reader_package(source.path(), "story", &source.path().join("out")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("targets unknown scene `missing`")
        );

        let package = ReaderPackage {
            discoveries: Default::default(),
            schema: READER_PACKAGE_SCHEMA,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: String::new(),
                markdown: String::new(),
            }],
            entry: "start".into(),
            choices: BTreeMap::from([(
                "start".into(),
                vec![ReaderChoice {
                    requires: Default::default(),
                    rules: Default::default(),
                    label: "Broken".into(),
                    to: "missing".into(),
                }],
            )]),
            endings: BTreeSet::new(),
        };
        assert!(validate_reader_package(&package).is_err());
        Ok(())
    }

    #[test]
    fn rejected_scenes_and_existing_destinations_are_never_published() -> Result<()> {
        let source = tempfile::tempdir()?;
        let mut book = book(source.path());
        book.scenes[1].status = "Rejected".into();
        book.save(source.path())?;
        let destination = source.path().join("out");
        assert!(
            export_reader_package(source.path(), "story", &destination)
                .unwrap_err()
                .to_string()
                .contains("rejected scene")
        );
        assert!(!destination.exists());

        book.scenes[1].status.clear();
        book.save(source.path())?;
        fs::create_dir(&destination)?;
        fs::write(destination.join("keep"), "keep")?;
        assert!(export_reader_package(source.path(), "story", &destination).is_err());
        assert_eq!(fs::read_to_string(destination.join("keep"))?, "keep");
        Ok(())
    }

    #[test]
    fn load_rejects_a_manifest_with_unknown_graph_target() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join(MANUSCRIPT_DIR))?;
        fs::write(root.join(MANUSCRIPT_DIR).join("start.md"), "text")?;
        let mut value: Value = serde_json::to_value(ReaderPackage {
            discoveries: Default::default(),
            schema: READER_PACKAGE_SCHEMA,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: String::new(),
                markdown: String::new(),
            }],
            entry: "start".into(),
            choices: BTreeMap::new(),
            endings: BTreeSet::new(),
        })?;
        value["choices"] = json!({"start":[{"label":"Go","to":"gone"}]});
        fs::write(root.join(READER_PACKAGE_FILE), serde_json::to_vec(&value)?)?;
        assert!(load_reader_package(root).is_err());
        Ok(())
    }
}
