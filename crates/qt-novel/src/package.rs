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
mod twee;
pub use formats::*;
pub use twee::export_twee;

/// The filename containing the versioned reader-package manifest.
pub const READER_PACKAGE_FILE: &str = "reader-package.json";
/// The filename containing the deterministic revision identifier for an exported package.
pub const READER_PACKAGE_REVISION_FILE: &str = "revision.txt";
const MANUSCRIPT_DIR: &str = "manuscript";
/// The reader-package schema written and accepted by this version of qt.
pub const READER_PACKAGE_SCHEMA: u32 = 6;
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
    /// Public names for the discoveries that represent carried items.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inventory_items: BTreeMap<String, String>,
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
    /// Optional reader-safe prose selected after its discovery flag is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<crate::ProseVariant>,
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
    /// The manifest deliberately omits base Markdown, so the revision representation includes it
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
                    variant: scene.variant.as_ref(),
                })
                .collect(),
            entry: &self.entry,
            discoveries: &self.discoveries,
            choices: &self.choices,
            endings: &self.endings,
            inventory_items: &self.inventory_items,
        };
        let bytes = serde_json::to_vec(&public)
            .expect("reader package revision fields must serialize to JSON");
        format!("{:x}", Sha256::digest(bytes))
    }
}

/// Canonical public representation hashed by [`ReaderPackage::revision_id`].
/// This stays separate from the manifest so base Markdown remains external.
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    inventory_items: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct ReaderSceneRevision<'a> {
    id: &'a str,
    title: &'a str,
    markdown: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    variant: Option<&'a crate::ProseVariant>,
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
        if let Some(variant) = &scene.variant {
            ensure!(
                package.schema >= 4,
                "Conditional prose requires reader package schema 4"
            );
            variant
                .validate()
                .with_context(|| format!("invalid conditional prose for scene `{}`", scene.id))?;
        }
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
    ensure!(
        package.schema >= 5 || package.inventory_items.is_empty(),
        "Inventory requires reader package schema 5"
    );
    ensure!(
        package.schema >= 6
            || package
                .choices
                .values()
                .flatten()
                .all(|c| c.rules.counter.is_none()),
        "Counters require reader package schema 6"
    );
    let counter_ids: BTreeSet<_> = package
        .choices
        .values()
        .flatten()
        .filter_map(|choice| choice.rules.counter.as_ref().map(|counter| &counter.id))
        .collect();
    ensure!(
        counter_ids.len() <= 128,
        "A story may use at most 128 counter IDs."
    );
    let declared = package
        .discoveries
        .values()
        .flatten()
        .chain(
            package
                .choices
                .values()
                .flatten()
                .flat_map(|c| &c.rules.grant),
        )
        .cloned()
        .collect();
    StoryStructure::validate_inventory(&package.inventory_items, &declared)?;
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

    let structure = StoryStructure::load(root)?;
    let conditions = structure
        .as_ref()
        .map(StoryStructure::condition_revision)
        .transpose()?
        .unwrap_or_default();
    let graph = match structure.as_ref() {
        Some(structure) => graph_from_structure(structure)?,
        None => linear_graph(&book)?,
    };
    let scenes = book
        .scenes
        .iter()
        .map(|scene| {
            let markdown = read_source_scene(root, scene)?;
            Ok(ReaderScene {
                id: scene.id.clone(),
                title: scene.title.clone(),
                variant: structure
                    .as_ref()
                    .map(|structure| structure.approved_variant(&scene.id, &markdown, &conditions))
                    .transpose()?
                    .flatten()
                    .cloned(),
                markdown,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ReaderPackage {
        schema: if graph
            .choices
            .values()
            .flatten()
            .any(|c| c.rules.counter.is_some())
        {
            6
        } else if structure
            .as_ref()
            .is_some_and(|s| !s.inventory_items.is_empty())
        {
            5
        } else if scenes.iter().any(|scene| scene.variant.is_some()) {
            4
        } else if graph
            .choices
            .values()
            .flatten()
            .any(|c| !c.rules.is_empty())
        {
            3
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
        inventory_items: structure
            .as_ref()
            .map(|s| s.inventory_items.clone())
            .unwrap_or_default(),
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

    fn inventory_book(root: &Path) -> Result<Book> {
        let book = book(root);
        let ids: Vec<_> = book.scenes.iter().map(|scene| scene.id.clone()).collect();
        let mut graph = StoryStructure::default();
        graph.set_entry(&ids[0]);
        graph
            .discoveries
            .insert(ids[0].clone(), BTreeSet::from(["key".into()]));
        graph
            .inventory_items
            .insert("key".into(), "Brass <key> & tag".into());
        graph.add_choice(&ids[0], "Drop", &ids[1])?;
        graph.choices.get_mut(&ids[0]).unwrap()[0]
            .rules
            .remove
            .insert("key".into());
        graph.add_choice(&ids[1], "Pick up", &ids[0])?;
        graph.choices.get_mut(&ids[1]).unwrap()[0]
            .rules
            .grant
            .insert("key".into());
        graph.add_choice(&ids[1], "Leave", &ids[2])?;
        graph.toggle_ending(&ids[2])?;
        graph.save(root)?;
        Ok(book)
    }

    #[test]
    fn inventory_projection_is_validated_versioned_and_not_silently_lost() -> Result<()> {
        let source = tempfile::tempdir()?;
        inventory_book(source.path())?;
        let package = package_from_book(source.path(), "inventory-story")?;
        assert_eq!(package.schema, 5);
        assert_eq!(package.inventory_items["key"], "Brass <key> & tag");
        package.validate()?;
        let mut invalid = package.clone();
        invalid
            .inventory_items
            .insert("private".into(), "Secret".into());
        assert!(invalid.validate().is_err());
        invalid = package.clone();
        invalid.schema = 4;
        assert!(invalid.validate().is_err());
        invalid = package.clone();
        invalid.inventory_items.insert("key".into(), "  ".into());
        assert!(invalid.validate().is_err());
        invalid = package.clone();
        invalid
            .inventory_items
            .insert("key".into(), "Silver key".into());
        assert_ne!(package.revision_id(), invalid.revision_id());

        let edition = source.path().join("reader");
        export_reader_package(source.path(), "inventory-story", &edition)?;
        assert_eq!(load_reader_package(&edition)?, package);
        let html = source.path().join("reader.html");
        export_interactive_html(source.path(), "inventory-story", &html)?;
        let html = fs::read_to_string(html)?;
        assert!(html.contains("Brass &lt;key&gt; &amp; tag"));
        assert!(!html.contains("Brass <key>"));
        let twee = source.path().join("reader.twee");
        assert!(
            export_twee(source.path(), "inventory-story", &twee)
                .unwrap_err()
                .to_string()
                .contains("inventory")
        );
        assert!(!twee.exists());
        Ok(())
    }

    #[test]
    fn counter_projection_requires_schema_six_and_changes_revision() -> Result<()> {
        let source = tempfile::tempdir()?;
        inventory_book(source.path())?;
        let mut graph = StoryStructure::load(source.path())?.unwrap();
        let entry = graph.entry.clone().unwrap();
        graph.choices.get_mut(&entry).unwrap()[0].rules.counter =
            serde_json::from_value::<crate::ChoiceRules>(json!({
                "counter": {"id": "fuel", "min": 1, "max": 9, "add": -1}
            }))?
            .counter;
        graph.save(source.path())?;
        let package = package_from_book(source.path(), "inventory-story")?;
        assert_eq!(package.schema, 6);
        package.validate()?;
        let mut old_schema = package.clone();
        old_schema.schema = 5;
        assert!(old_schema.validate().is_err());
        let mut changed = package.clone();
        changed.choices.get_mut(&entry).unwrap()[0].rules.counter =
            serde_json::from_value::<crate::ChoiceRules>(json!({
                "counter": {"id": "fuel", "min": 1, "max": 9, "add": -2}
            }))?
            .counter;
        assert_ne!(package.revision_id(), changed.revision_id());
        let mut many = package.clone();
        let template = many.choices[&entry][0].clone();
        many.choices.insert(
            entry.clone(),
            (0..128)
                .map(|i| {
                    let mut choice = template.clone();
                    choice.label = format!("Choice {i}");
                    choice.rules.counter.as_mut().unwrap().id = format!("counter-{i}");
                    choice
                })
                .collect(),
        );
        many.validate()?;
        let mut extra = template;
        extra.label = "Extra choice".into();
        extra.rules.counter.as_mut().unwrap().id = "counter-128".into();
        many.choices.get_mut(&entry).unwrap().push(extra);
        assert!(
            many.validate()
                .unwrap_err()
                .to_string()
                .contains("128 counter IDs")
        );
        let twee = source.path().join("reader.twee");
        assert!(
            export_twee(source.path(), "inventory-story", &twee)
                .unwrap_err()
                .to_string()
                .contains("counter rule")
        );
        assert!(!twee.exists());
        Ok(())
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
            inventory_items: Default::default(),
            schema: 1,
            story_id: "story".into(),
            title: "Story".into(),
            author: "Author".into(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: "Start".into(),
                markdown: "First version".into(),
                variant: None,
            }],
            entry: "start".into(),
            discoveries: Default::default(),
            choices: Default::default(),
            endings: BTreeSet::from(["start".into()]),
        };
        let revision = package.revision_id();
        // Existing feedback and comparisons refer to this pre-variant revision.
        assert_eq!(
            revision,
            "18fde7c8f6661d62f5244a24ca7a327bb3203919115d7e4091ab160ddd9fd1a3"
        );
        assert!(
            revision
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        );
        assert_eq!(revision, package.revision_id());

        let mut edited = package.clone();
        edited.scenes[0].markdown = "Second version".into();
        assert_ne!(revision, edited.revision_id());
        let mut conditional = package.clone();
        conditional.schema = READER_PACKAGE_SCHEMA;
        conditional.scenes[0].variant = Some(crate::ProseVariant {
            flag: "key".into(),
            markdown: "Second telling".into(),
        });
        assert_ne!(revision, conditional.revision_id());
        assert!(validate_reader_package(&conditional).is_ok());
        let reviewed = conditional.revision_id();
        conditional.scenes[0]
            .variant
            .as_mut()
            .unwrap()
            .markdown
            .push('!');
        assert_ne!(reviewed, conditional.revision_id());
        conditional.schema = 3;
        assert!(validate_reader_package(&conditional).is_err());
        Ok(())
    }

    #[test]
    fn loading_recomputes_revision_after_package_edits() -> Result<()> {
        let root = tempfile::tempdir()?;
        let package = ReaderPackage {
            inventory_items: Default::default(),
            schema: 1,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: "Start".into(),
                markdown: "Before".into(),
                variant: None,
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
            inventory_items: Default::default(),
            discoveries: Default::default(),
            schema: READER_PACKAGE_SCHEMA,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: String::new(),
                markdown: String::new(),
                variant: None,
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
            inventory_items: Default::default(),
            discoveries: Default::default(),
            schema: READER_PACKAGE_SCHEMA,
            story_id: "story".into(),
            title: "Story".into(),
            author: String::new(),
            scenes: vec![ReaderScene {
                id: "start".into(),
                title: String::new(),
                markdown: String::new(),
                variant: None,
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
