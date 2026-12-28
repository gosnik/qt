//! A portable, author-facing snapshot of the story notebook.
//!
//! Unlike a reader package this deliberately contains planning and canon notes, but it only
//! copies the six notebook collections.  It never copies workspace state, sessions, research,
//! or arbitrary files from the book root.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{ensure_regular_file, validate_id, write_new};
use crate::{Book, Scene, book::ensure_no_symlink_components};

/// The manifest written into an author bible package directory.
pub const AUTHOR_BIBLE_FILE: &str = "author-bible.json";
/// The author-bible schema supported by this version of qt.
pub const AUTHOR_BIBLE_SCHEMA: u32 = 1;

const NOTEBOOK_FILE: &str = "story/notes.json";
const COLLECTIONS: [&str; 6] = [
    "entities",
    "relationships",
    "notes",
    "threads",
    "arcs",
    "plans",
];

/// An author-facing, self-contained projection of a book and its notebook.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AuthorBible {
    pub schema: u32,
    pub story_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    pub scenes: Vec<AuthorBibleScene>,
    #[serde(default)]
    pub entities: Vec<Value>,
    #[serde(default)]
    pub relationships: Vec<Value>,
    #[serde(default)]
    pub notes: Vec<Value>,
    #[serde(default)]
    pub threads: Vec<Value>,
    #[serde(default)]
    pub arcs: Vec<Value>,
    #[serde(default)]
    pub plans: Vec<Value>,
}

/// A scene reference available to notebook evidence and planning records.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AuthorBibleScene {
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

impl From<&Scene> for AuthorBibleScene {
    fn from(scene: &Scene) -> Self {
        Self {
            id: scene.id.clone(),
            title: scene.title.clone(),
            chapter: scene.chapter.clone(),
            pov: scene.pov.clone(),
            day: scene.day,
            location: scene.location.clone(),
            status: scene.status.clone(),
            summary: scene.summary.clone(),
        }
    }
}

impl AuthorBible {
    /// Checks schema, record identities, and every standard scene reference.
    pub fn validate(&self) -> Result<()> {
        validate_author_bible(self)
    }
}

/// Load and validate an author-bible package.  No source workspace is accessed.
pub fn load_author_bible(destination: &Path) -> Result<AuthorBible> {
    ensure_no_symlink_components(destination)?;
    let manifest = destination.join(AUTHOR_BIBLE_FILE);
    ensure_no_symlink_components(&manifest)?;
    ensure_regular_file(&manifest)?;
    let package: AuthorBible = serde_json::from_slice(&fs::read(&manifest)?)
        .with_context(|| format!("parsing {}", manifest.display()))?;
    package.validate()?;
    Ok(package)
}

/// Exports a new author bible directory. `destination` must not already exist.
///
/// The caller holds [`crate::with_book_lock`].  Legacy notebook records without an `id` receive
/// one here, once, through an atomic notebook rewrite; later exports keep those IDs even if the
/// author reorders records.  No rewrite occurs when every record is already identified.
pub fn export_author_bible(root: &Path, story_id: &str, destination: &Path) -> Result<()> {
    validate_id(story_id).context("invalid story id")?;
    ensure!(
        Book::pending_restore(root)?.is_none(),
        "finish restoring the novel before exporting"
    );
    let book = Book::load(root)?;
    let (notebook, changed, notebook_snapshot) = load_notebook_for_export(root)?;
    let package = author_bible_from_book(story_id, &book, &notebook);
    package.validate()?;

    ensure_no_symlink_components(destination)?;
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .context("author bible destination must have a parent directory")?;
    ensure_no_symlink_components(parent)?;
    fs::create_dir(destination)
        .with_context(|| format!("creating author bible {}", destination.display()))?;

    // The lock makes this the current notebook revision; write it before publishing the matching
    // projection, and only when migration actually added IDs.
    if changed {
        let path = root.join(NOTEBOOK_FILE);
        ensure!(
            fs::read(&path)
                .with_context(|| format!("reading story notebook {}", path.display()))?
                == notebook_snapshot,
            "story notebook changed during export; retry"
        );
        crate::book::atomic_write(
            &path,
            &serde_json::to_vec_pretty(&notebook).context("serializing story notebook")?,
        )?;
    }
    write_new(
        &destination.join(AUTHOR_BIBLE_FILE),
        &serde_json::to_vec_pretty(&package).context("serializing author bible")?,
    )?;
    crate::book::sync_directory(destination)?;
    Ok(())
}

/// Validates a decoded package without accessing the filesystem.
pub fn validate_author_bible(package: &AuthorBible) -> Result<()> {
    ensure!(
        package.schema == AUTHOR_BIBLE_SCHEMA,
        "unsupported author bible schema {}",
        package.schema
    );
    validate_id(&package.story_id).context("invalid story id")?;
    ensure!(
        !package.title.trim().is_empty(),
        "author bible title cannot be blank"
    );
    let mut scenes = BTreeSet::new();
    for scene in &package.scenes {
        validate_id(&scene.id).with_context(|| format!("invalid scene id {:?}", scene.id))?;
        ensure!(
            scenes.insert(scene.id.as_str()),
            "duplicate scene id `{}`",
            scene.id
        );
    }
    for (name, records) in collections(package) {
        validate_records(name, records, &scenes)?;
    }
    let mut entities = BTreeMap::new();
    for record in &package.entities {
        let record = record
            .as_object()
            .context("author bible `entities` records must be objects")?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .context("author bible `entities` record is missing id")?;
        entities.insert(id, record.get("kind").and_then(Value::as_str));
    }
    for relationship in &package.relationships {
        let relationship = relationship
            .as_object()
            .context("author bible `relationships` records must be objects")?;
        for endpoint in ["from", "to"] {
            let id = relationship
                .get(endpoint)
                .with_context(|| format!("Relationship missing {endpoint}"))?;
            validate_entity_reference("relationships", endpoint, id, &entities, None)?;
        }
    }
    for note in &package.notes {
        let note = note
            .as_object()
            .context("author bible `notes` records must be objects")?;
        if let Some(id) = note.get("subject_id") {
            validate_entity_reference("notes", "subject_id", id, &entities, None)?;
        }
        if let Some(known_by) = note.get("known_by").and_then(Value::as_array) {
            for item in known_by {
                if let Some(id) = item.get("character_id") {
                    validate_entity_reference(
                        "notes",
                        "known_by.character_id",
                        id,
                        &entities,
                        Some("character"),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn author_bible_from_book(story_id: &str, book: &Book, notebook: &Value) -> AuthorBible {
    let values = |name| {
        notebook
            .get(name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    AuthorBible {
        schema: AUTHOR_BIBLE_SCHEMA,
        story_id: story_id.to_owned(),
        title: book.title.clone(),
        author: book.author.clone(),
        scenes: book.scenes.iter().map(AuthorBibleScene::from).collect(),
        entities: values("entities"),
        relationships: values("relationships"),
        notes: values("notes"),
        threads: values("threads"),
        arcs: values("arcs"),
        plans: values("plans"),
    }
}

fn collections(package: &AuthorBible) -> [(&str, &[Value]); 6] {
    [
        ("entities", &package.entities),
        ("relationships", &package.relationships),
        ("notes", &package.notes),
        ("threads", &package.threads),
        ("arcs", &package.arcs),
        ("plans", &package.plans),
    ]
}

fn load_notebook_for_export(root: &Path) -> Result<(Value, bool, Vec<u8>)> {
    let path = root.join(NOTEBOOK_FILE);
    ensure_no_symlink_components(&path)?;
    let metadata = fs::symlink_metadata(&path)
        .with_context(|| format!("inspecting story notebook {}", path.display()))?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "{} must be a regular file",
        path.display()
    );
    let snapshot = fs::read(&path)?;
    let mut notebook: Value = serde_json::from_slice(&snapshot)
        .with_context(|| format!("parsing story notebook {}", path.display()))?;
    let object = notebook
        .as_object_mut()
        .context("story notebook must contain a JSON object")?;
    let mut changed = false;
    for category in COLLECTIONS {
        let Some(value) = object.get_mut(category) else {
            continue;
        };
        let records = value
            .as_array_mut()
            .with_context(|| format!("story notebook `{category}` must be an array"))?;
        changed |= assign_ids(category, records)?;
        if category == "arcs" {
            for arc in records {
                if let Some(beats) = arc.get_mut("beats") {
                    changed |= assign_ids(
                        "beat",
                        beats
                            .as_array_mut()
                            .context("Expected an array of arc beats")?,
                    )?;
                }
            }
        }
    }
    Ok((notebook, changed, snapshot))
}

// IDs are local to a collection (and, for beats, to the owning arc).
// Preserve user-supplied IDs and reject malformed ones instead of replacing them.
fn assign_ids(category: &str, records: &mut [Value]) -> Result<bool> {
    let mut used = BTreeSet::new();
    for record in records.iter() {
        let object = record
            .as_object()
            .with_context(|| format!("Expected objects in {category}"))?;
        if let Some(id) = object.get("id") {
            let id = id
                .as_str()
                .with_context(|| format!("Invalid {category} ID"))?;
            validate_id(id)?;
            ensure!(used.insert(id.to_owned()), "Duplicate {category} ID `{id}`");
        }
    }
    let prefix = format!("{category}-{}", Utc::now().format("%Y%m%d%H%M%S%f"));
    let mut serial = 0;
    let mut changed = false;
    for record in records {
        if record.get("id").is_some() {
            continue;
        }
        loop {
            serial += 1;
            let id = format!("{prefix}-{serial}");
            if used.insert(id.clone()) {
                record["id"] = Value::String(id);
                changed = true;
                break;
            }
        }
    }
    Ok(changed)
}

fn validate_records(name: &str, records: &[Value], scenes: &BTreeSet<&str>) -> Result<()> {
    let mut ids = BTreeSet::new();
    for record in records {
        let object = record
            .as_object()
            .with_context(|| format!("author bible `{name}` records must be objects"))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .with_context(|| format!("author bible `{name}` record is missing id"))?;
        validate_id(id).with_context(|| format!("invalid `{name}` record id `{id}`"))?;
        ensure!(ids.insert(id), "duplicate `{name}` record id `{id}`");
        validate_scene_references(name, object, scenes)?;
    }
    Ok(())
}

fn validate_scene_references(
    category: &str,
    record: &Map<String, Value>,
    scenes: &BTreeSet<&str>,
) -> Result<()> {
    for field in [
        "scene",
        "opened_scene",
        "resolved_scene",
        "closed_scene",
        "completed_scene",
    ] {
        if let Some(value) = record.get(field) {
            validate_scene_reference(category, field, value, scenes)?;
        }
    }
    if let Some(sources) = record.get("sources") {
        for source in sources
            .as_array()
            .with_context(|| format!("author bible `{category}` sources must be an array"))?
        {
            let source = source
                .as_object()
                .with_context(|| format!("author bible `{category}` source must be an object"))?;
            if let Some(scene) = source.get("scene") {
                validate_scene_reference(category, "sources.scene", scene, scenes)?;
            }
        }
    }
    if let Some(beats) = record.get("beats") {
        let mut beat_ids = BTreeSet::new();
        for beat in beats
            .as_array()
            .with_context(|| format!("author bible `{category}` beats must be an array"))?
        {
            let beat = beat
                .as_object()
                .with_context(|| format!("author bible `{category}` beat must be an object"))?;
            let id = beat
                .get("id")
                .and_then(Value::as_str)
                .with_context(|| format!("author bible `{category}` beat is missing id"))?;
            validate_id(id).with_context(|| format!("invalid `{category}` beat id `{id}`"))?;
            ensure!(beat_ids.insert(id), "duplicate `{category}` beat id `{id}`");
            if let Some(scene) = beat.get("scene") {
                validate_scene_reference(category, "beats.scene", scene, scenes)?;
            }
        }
    }
    if let Some(known_by) = record.get("known_by") {
        for item in known_by
            .as_array()
            .with_context(|| format!("author bible `{category}` known_by must be an array"))?
        {
            let item = item.as_object().with_context(|| {
                format!("author bible `{category}` known_by item must be an object")
            })?;
            if let Some(scene) = item.get("scene") {
                validate_scene_reference(category, "known_by.scene", scene, scenes)?;
            }
        }
    }
    if let Some(reader_at) = record.get("reader_at") {
        for scene in reader_at
            .as_array()
            .with_context(|| format!("author bible `{category}` reader_at must be an array"))?
        {
            validate_scene_reference(category, "reader_at", scene, scenes)?;
        }
    }
    Ok(())
}

fn validate_entity_reference(
    category: &str,
    field: &str,
    value: &Value,
    entities: &BTreeMap<&str, Option<&str>>,
    expected_kind: Option<&str>,
) -> Result<()> {
    let id = value
        .as_str()
        .with_context(|| format!("author bible `{category}` {field} must be an entity id"))?;
    let kind = entities.get(id).with_context(|| {
        format!("author bible `{category}` {field} references unknown entity `{id}`")
    })?;
    if let Some(expected_kind) = expected_kind {
        ensure!(
            *kind == Some(expected_kind),
            "author bible `{category}` {field} must reference a {expected_kind} entity"
        );
    }
    Ok(())
}

fn validate_scene_reference(
    category: &str,
    field: &str,
    value: &Value,
    scenes: &BTreeSet<&str>,
) -> Result<()> {
    let scene = value
        .as_str()
        .with_context(|| format!("author bible `{category}` {field} must be a scene id"))?;
    ensure!(
        scenes.contains(scene),
        "author bible `{category}` {field} references unknown scene `{scene}`"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn export_migrates_legacy_records_and_round_trips_author_data() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let book = Book::create(root, "The Archive")?;
        let scene = &book.scenes[0].id;
        let notebook = json!({
            "schema": 1,
            "private_top_level": "not exported",
            "entities": [{"id":"ava","name":"Ava","kind":"character","sources":[{"scene":scene}]}],
            "relationships": [{"from":"ava","label":"knows","to":"ava","sources":[{"scene":scene}]}],
            "notes": [{"kind":"secret","subject":"Ava","claim":"keeps a key","sources":[{"scene":scene}]},
                      {"kind":"fact","subject":"Ava","claim":"has a boat","sources":[{"scene":scene}]}],
            "threads": [{"title":"The key","opened_scene":scene}],
            "arcs": [{"id":"a".repeat(128),"title":"Ava changes","beats":[{"scene":scene,"text":"Leaves"}]}],
            "plans": [{"title":"Return","scene":scene,"text":"Maybe"}]
        });
        fs::write(
            root.join(NOTEBOOK_FILE),
            serde_json::to_vec_pretty(&notebook)?,
        )?;
        fs::write(root.join("research/private.md"), "do not copy")?;

        let destination = root.join("author-bible");
        export_author_bible(root, "the-archive", &destination)?;
        let loaded = load_author_bible(&destination)?;
        assert_eq!(loaded.title, "The Archive");
        assert_eq!(loaded.scenes[0].id, *scene);
        assert_eq!(loaded.notes[0]["kind"], "secret");
        let beat_id = loaded.arcs[0]["beats"][0]["id"].as_str().unwrap();
        validate_id(beat_id)?;
        for (_, records) in collections(&loaded) {
            assert!(records.iter().all(|record| record["id"].is_string()));
        }
        assert!(!destination.join("research").exists());
        assert!(
            !fs::read_to_string(destination.join(AUTHOR_BIBLE_FILE))?.contains("private_top_level")
        );

        let migrated: Value = serde_json::from_slice(&fs::read(root.join(NOTEBOOK_FILE))?)?;
        let note_id = migrated["notes"][0]["id"].clone();
        let mut reordered = migrated;
        reordered["notes"][0]["claim"] = json!("hid the key");
        reordered["notes"].as_array_mut().unwrap().reverse();
        fs::write(
            root.join(NOTEBOOK_FILE),
            serde_json::to_vec_pretty(&reordered)?,
        )?;
        export_author_bible(root, "the-archive", &root.join("author-bible-again"))?;
        let again = load_author_bible(&root.join("author-bible-again"))?;
        assert_eq!(again.notes[1]["id"], note_id);
        assert_eq!(again.arcs[0]["beats"][0]["id"], beat_id);
        Ok(())
    }

    #[test]
    fn author_record_ids_remain_portable_for_maximum_length_scene_ids() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let mut book = Book::create(root, "Long IDs")?;
        let scene = "s".repeat(128);
        book.scenes[0].id = scene.clone();
        book.save(root)?;
        let note = crate::StoryEntry::Fact {
            subject: "Ferry".into(),
            attribute: "Status".into(),
            claim: "Departed".into(),
            known_by: String::new(),
            quote: "Gone".into(),
            state: "approved".into(),
        };
        let original = crate::starter_notes();
        let text = note.append(&original, &scene)?;
        fs::write(root.join(NOTEBOOK_FILE), text)?;
        let destination = root.join("private");
        export_author_bible(root, "ferry", &destination)?;
        let package = load_author_bible(&destination)?;
        assert_eq!(package.notes[0]["sources"][0]["scene"], scene);
        Ok(())
    }

    #[test]
    fn complete_notebook_is_not_rewritten_and_unknown_scene_is_rejected() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let book = Book::create(root, "The Archive")?;
        let notebook = json!({
            "entities": [], "relationships": [],
            "notes": [{"id":"note-1","scene":book.scenes[0].id}],
            "threads": [], "arcs": [], "plans": []
        });
        let original = serde_json::to_string(&notebook)?;
        fs::write(root.join(NOTEBOOK_FILE), &original)?;
        export_author_bible(root, "the-archive", &root.join("author-bible"))?;
        assert_eq!(fs::read_to_string(root.join(NOTEBOOK_FILE))?, original);

        let mut package = load_author_bible(&root.join("author-bible"))?;
        package
            .threads
            .push(json!({"id":"question","closed_scene":"missing"}));
        assert!(package.validate().is_err());
        package.threads.clear();
        package
            .arcs
            .push(json!({"id":"arc","completed_scene":"missing"}));
        assert!(package.validate().is_err());
        package.arcs.clear();
        package.notes[0]["scene"] = Value::String("missing".into());
        assert!(package.validate().is_err());
        Ok(())
    }
}
