//! Project-local story notes and the read-only reports built from them.
//!
//! `story/notes.json` deliberately remains ordinary JSON.  It is small enough to edit by
//! hand and every assertion carries a scene source, so generated prose never becomes the
//! only record of where a fact came from.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

use crate::{Book, Scene};
mod bible;
mod condition;
mod continuity;
mod entities;
pub mod symbols;
pub use bible::*;
pub use continuity::Viewpoint;
pub(crate) use continuity::{paired_facts, prefix_facts, route_report, scoped_facts};
pub(crate) use entities::entity_map;
pub use entities::resolved_notes;

const NOTES_PATH: &str = "story/notes.json";

/// The initial, editable story notebook.  `state` is one of `proposed`, `approved`, or
/// `rejected`; only approved notes are treated as established by continuity reports.
pub fn starter_notes() -> String {
    serde_json::to_string_pretty(&json!({
        "schema": 1,
        "notes": [],
        "entities": [],
        "relationships": [],
        "threads": [],
        "arcs": [],
        "plans": [],
        "_schema": {
            "entity": {
                "id":"unique-id", "name":"display name",
                "kind":"character|location|object|organisation|world",
                "description":"optional description",
                "sources":[{"scene":"scene-id","quote":"optional supporting text"}]
            },
            "relationship": {
                "from":"entity-id","label":"relationship","to":"entity-id",
                "state":"proposed|approved|rejected",
                "sources":[{"scene":"scene-id","quote":"optional supporting text"}]
            },
            "note": {
                "id": "unique-id",
                "kind": "fact|belief|secret",
                "subject": "who or what this concerns",
                "subject_id": "optional linked entity ID",
                "attribute": "the specific property claimed (for example eye_colour)",
                "claim": "the established statement",
                "state": "proposed|approved|rejected",
                "sources": [{"scene": "scene-id", "quote": "optional supporting text"}],
                "known_by": [{"character": "Name", "character_id": "optional linked character ID", "scene": "scene-id"}],
                "reader_at": ["scene-id"],
                "tags": ["optional"]
            },
            "thread": {
                "id": "unique-id", "title": "open question", "state": "open|resolved|planned",
                "opened_scene": "scene-id", "resolved_scene": "scene-id", "sources": [{"scene": "scene-id"}]
            },
            "arc": {"id": "unique-id", "title": "character or plot arc", "state": "planned|active|complete", "beats": [{"scene": "scene-id", "text": "beat"}]},
            "plan": {"id": "unique-id", "title": "future option", "state": "planned|approved|rejected", "scene": "scene-id", "text": "not established canon"}
        }
    }))
    .expect("serializing static JSON cannot fail")
}

/// Render one of the story notebook reports. `through` is an inclusive scene boundary and
/// prevents a point-of-view report from revealing facts introduced later in the manuscript.
pub fn report(
    root: &Path,
    book: &Book,
    view: &str,
    query: &str,
    through: Option<&str>,
) -> Result<String> {
    crate::ManuscriptIndex::default().report(root, book, view, query, through)
}

impl crate::ManuscriptIndex {
    pub fn report(
        &self,
        root: &Path,
        book: &Book,
        view: &str,
        query: &str,
        through: Option<&str>,
    ) -> Result<String> {
        let scenes = visible_scenes(book, through)?;
        let query = if matches!(view, "profile" | "character") && query.trim().starts_with('@') {
            query.trim().to_owned()
        } else {
            query.trim().to_lowercase()
        };

        let notebook = || -> Result<Value> {
            let mut data = load_notes(root)?;
            entities::resolve(&mut data, Some(&scenes))?;
            Ok(data)
        };
        let heading = format!("{} — {}", book.title, view);
        let body = match view {
            "search" => {
                let mut notebook = optional_notes(root)?;
                // Broken links must not prevent searching the manuscript itself.
                if entities::resolve(&mut notebook, Some(&scenes)).is_err() {
                    notebook = Value::Null;
                }
                search(
                    self,
                    root,
                    &scenes,
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &query,
                )?
            }
            "bible" => {
                let notebook = notebook()?;
                entities::directory(&notebook, &scenes, &query)?
                    + &bible(
                        &visible_records(&array(&notebook, "notes"), &scenes),
                        &query,
                        &scenes,
                    )
            }
            "profile" => {
                let notebook = notebook()?;
                let notes = visible_records(&array(&notebook, "notes"), &scenes);
                let mut lines = vec![format!("Profile for {query}")];
                for note in notes
                    .iter()
                    .filter(|n| matches_identity(n, "subject", "subject_id", &query))
                {
                    lines.push(fact_detail(note));
                }
                lines.push("\nViewpoint scenes".to_owned());
                for scene in scenes.iter().filter(|s| s.pov.to_lowercase() == query) {
                    lines.push(format!(
                        "{} · {} · {} · {}",
                        scene.id, scene.title, scene.location, scene.summary
                    ));
                }
                lines.push(format!("\n{}", character(&notes, &query, &scenes)));
                lines.join("\n")
            }
            "character" => {
                let notebook = notebook()?;
                character(
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &query,
                    &scenes,
                )
            }
            "timeline" => timeline(&scenes),
            "continuity" => {
                let notebook = notebook()?;
                continuity(
                    &scenes,
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &visible_records(&array(&notebook, "threads"), &scenes),
                )
            }
            "threads" => {
                let notebook = load_notes(root)?;
                threads_report(
                    &visible_records(&array(&notebook, "threads"), &scenes),
                    &scenes,
                )
            }
            "arcs" => {
                let notebook = load_notes(root)?;
                cards(
                    "Arcs",
                    &visible_records(&array(&notebook, "arcs"), &scenes),
                    &scenes,
                )
            }
            "pacing" => pacing(root, &scenes, book.target)?,
            "outline" => {
                let notebook = optional_notes(root)?;
                outline(
                    &scenes,
                    &visible_records(&array(&notebook, "plans"), &scenes),
                    &visible_records(&array(&notebook, "arcs"), &scenes),
                )
            }
            _ => bail!(
                "unknown story view `{view}` (expected search, bible, profile, character, timeline, continuity, threads, arcs, pacing, or outline)"
            ),
        };
        Ok(format!("{heading}\n{}\n{body}\n", underline(&heading, '=')))
    }
}

fn load_notes(root: &Path) -> Result<Value> {
    load_notes_with_limit(root, u64::MAX)
}

fn load_notes_with_limit(root: &Path, limit: u64) -> Result<Value> {
    let path = root.join(NOTES_PATH);
    crate::book::ensure_no_symlink_components(&path)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"schema": 1, "notes": [], "threads": [], "arcs": [], "plans": []}));
        }
        Err(error) => return Err(error).with_context(|| format!("inspecting {}", path.display())),
    };
    if metadata.file_type().is_symlink() {
        bail!("refusing symlinked story notebook {}", path.display());
    }
    if !metadata.is_file() {
        bail!("{} must be a regular file", path.display());
    }
    anyhow::ensure!(
        metadata.len() <= limit,
        "Comparison incomplete. Story notebook exceeds 4 MiB."
    );
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let value: Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    if !value.is_object() {
        bail!("{} must contain a JSON object", path.display());
    }
    Ok(value)
}

/// Scene-derived reports should remain usable while an author repairs ordinary malformed
/// JSON. A symlink is different: it is explicitly refused rather than silently followed.
fn optional_notes(root: &Path) -> Result<Value> {
    let path = root.join(NOTES_PATH);
    crate::book::ensure_no_symlink_components(&path)?;
    Ok(load_notes(root).unwrap_or_else(
        |_| json!({"schema": 1, "notes": [], "threads": [], "arcs": [], "plans": []}),
    ))
}

fn visible_scenes<'a>(book: &'a Book, through: Option<&str>) -> Result<Vec<&'a Scene>> {
    match through {
        None => Ok(book.scenes.iter().collect()),
        Some(id) => {
            let end = book
                .scenes
                .iter()
                .position(|scene| scene.id == id)
                .with_context(|| format!("unknown scene `{id}`"))?;
            Ok(book.scenes[..=end].iter().collect())
        }
    }
}

fn array(value: &Value, name: &str) -> Vec<Value> {
    value
        .get(name)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn text(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn sources(value: &Value) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(scene) = value.get("scene").and_then(Value::as_str) {
        found.push(scene.to_owned());
    }
    for source in array(value, "sources") {
        if let Some(scene) = source.get("scene").and_then(Value::as_str) {
            found.push(scene.to_owned());
        }
    }
    found.sort();
    found.dedup();
    found
}

fn visible_record(value: &Value, scenes: &[&Scene]) -> bool {
    // A manuscript-order boundary cannot establish route-specific evidence.
    if value.get("route_condition").is_some() {
        return false;
    }
    let ids: Vec<_> = scenes.iter().map(|s| s.id.as_str()).collect();
    for field in ["scene", "opened_scene"] {
        if let Some(scene) = value.get(field).and_then(Value::as_str)
            && !ids.contains(&scene)
        {
            return false;
        }
    }
    let refs = sources(value);
    refs.is_empty() || refs.iter().any(|id| ids.contains(&id.as_str()))
}

/// Remove later evidence from a record before it reaches any report. A thread resolved in a
/// future scene remains visible as open; likewise an arc completed later remains active.
fn visible_records(records: &[Value], scenes: &[&Scene]) -> Vec<Value> {
    let ids: Vec<_> = scenes.iter().map(|scene| scene.id.as_str()).collect();
    records
        .iter()
        .filter(|record| visible_record(record, scenes))
        .map(|record| {
            let mut record = record.clone();
            let Some(object) = record.as_object_mut() else {
                return record;
            };
            if let Some(events) = object.get_mut("reader_at").and_then(Value::as_array_mut) {
                events.retain(|id| id.as_str().is_some_and(|s| ids.contains(&s)));
            }
            for list in ["sources", "beats", "known_by"] {
                if let Some(items) = object.get_mut(list).and_then(Value::as_array_mut) {
                    items.retain(|item| {
                        let scene = text(item, "scene");
                        scene.is_empty() || ids.contains(&scene.as_str())
                    });
                }
            }
            for (field, fallback) in [
                ("resolved_scene", "open"),
                ("closed_scene", "open"),
                ("completed_scene", "active"),
            ] {
                if object
                    .get(field)
                    .and_then(Value::as_str)
                    .is_some_and(|scene| !ids.contains(&scene))
                {
                    object.remove(field);
                    object.insert("state".into(), Value::String(fallback.into()));
                }
            }
            record
        })
        .collect()
}

fn matches(value: &Value, query: &str) -> bool {
    query.is_empty() || value.to_string().to_lowercase().contains(query)
}

fn state(value: &Value) -> &str {
    value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("proposed")
}
fn label(value: &Value) -> String {
    let claim = claim_text(value);
    match value["kind"].as_str() {
        Some("belief") => format!("Belief · {claim}"),
        Some("secret") => format!("Secret · {claim}"),
        Some("fact" | "truth") => format!("Truth · {claim}"),
        _ => claim,
    }
}
fn claim_text(value: &Value) -> String {
    let title = text(value, "title");
    if !title.is_empty() {
        return title;
    }
    let mut subject = text(value, "subject");
    let attr = text(value, "attribute");
    if !attr.is_empty() {
        subject.push_str(&format!(" · {attr}"));
    }
    let claim = text(value, "claim");
    if subject.is_empty() {
        claim
    } else if claim.is_empty() {
        subject
    } else {
        format!("{subject}: {claim}")
    }
}
fn source_suffix(value: &Value) -> String {
    let s = sources(value);
    if s.is_empty() {
        String::new()
    } else {
        format!(" [source: {}]", s.join(", "))
    }
}
fn underline(s: &str, c: char) -> String {
    std::iter::repeat_n(c, s.chars().count()).collect()
}

fn search(
    index: &crate::ManuscriptIndex,
    root: &Path,
    scenes: &[&Scene],
    notes: &[Value],
    query: &str,
) -> Result<String> {
    if query.is_empty() {
        return Ok("Provide text to search notes and visible scenes.".into());
    }
    let mut lines = Vec::new();
    for note in notes
        .iter()
        .filter(|n| visible_record(n, scenes) && matches(n, query))
    {
        lines.push(format!(
            "NOTE {} ({}){}",
            label(note),
            state(note),
            source_suffix(note)
        ));
    }
    lines.extend(index.search(root, scenes, query)?);
    if lines.is_empty() {
        Ok("No matches.".into())
    } else {
        Ok(lines.join("\n"))
    }
}

fn fact_detail(note: &Value) -> String {
    let mut rendered = format!("{} ({}){}", label(note), state(note), source_suffix(note));
    if let Some(condition) = note.get("route_condition") {
        let state = if condition["absent"] == true {
            "absent"
        } else {
            "present"
        };
        let scope = match condition.get("scope") {
            None => "route only",
            Some(value) if value.as_str() == Some("passage") => "only in this passage",
            Some(_) => "invalid route scope",
        };
        rendered.push_str(&format!(" · {scope} · {} {state}", text(condition, "flag")));
        for requirement in array(condition, "additional") {
            let state = if requirement["absent"] == true {
                "absent"
            } else {
                "present"
            };
            rendered.push_str(&format!(" · {} {state}", text(&requirement, "flag")));
        }
    }
    for source in array(note, "sources") {
        let quote = text(&source, "quote");
        if !quote.is_empty() {
            rendered.push_str(&format!("\n    “{quote}”"));
        }
    }
    rendered
}

fn bible(notes: &[Value], query: &str, scenes: &[&Scene]) -> String {
    let mut out =
        vec!["Established facts (approved); proposals remain explicitly labelled.".into()];
    for n in notes
        .iter()
        .filter(|n| visible_record(n, scenes) && matches(n, query))
    {
        out.push(format!("- {}", fact_detail(n)));
    }
    if out.len() == 1 {
        out.push("- No matching notes.".into());
    }
    out.join("\n")
}

fn matches_identity(record: &Value, name: &str, id: &str, query: &str) -> bool {
    if let Some(key) = query.strip_prefix('@') {
        record[id] == key
    } else {
        text(record, name).to_lowercase() == query
    }
}

fn learned_at(note: &Value, query: &str, visible: &[&str]) -> Option<usize> {
    array(note, "known_by")
        .iter()
        .filter(|k| matches_identity(k, "character", "character_id", query))
        .filter_map(|k| visible.iter().position(|id| *id == text(k, "scene")))
        .min()
}

fn character(notes: &[Value], query: &str, scenes: &[&Scene]) -> String {
    if query.is_empty() {
        return "Provide a character name. Knowledge is shown only at or before the selected scene.".into();
    }
    let ids: Vec<_> = scenes.iter().map(|s| s.id.as_str()).collect();
    let mut out = vec![format!("Knowledge for {query}:")];
    for note in notes.iter().filter(|n| visible_record(n, scenes)) {
        if state(note) != "approved" {
            continue;
        }
        if let Some(learned) = learned_at(note, query, &ids) {
            out.push(format!(
                "- {} · learned in {}{}",
                label(note),
                ids[learned],
                source_suffix(note)
            ));
        }
    }
    if out.len() == 1 {
        out.push("- No sourced knowledge.".into());
    }
    out.join("\n")
}

#[cfg(test)]
fn route_knowledge(
    root: &Path,
    book: &Book,
    visited: &[String],
    character: &str,
) -> Result<String> {
    route_report(
        root,
        book,
        None,
        visited,
        Some(&Viewpoint::Character(character.into())),
        false,
    )
}

fn timeline(scenes: &[&Scene]) -> String {
    if scenes.is_empty() {
        return "No scenes.".into();
    }
    let mut chronological = scenes.to_vec();
    chronological.sort_by_key(|s| s.day);
    chronological
        .iter()
        .map(|s| {
            format!(
                "Day {} · {} · {} · {} ({})",
                s.day, s.chapter, s.id, s.title, s.location
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn continuity(scenes: &[&Scene], notes: &[Value], threads: &[Value]) -> String {
    let mut out = Vec::new();
    for pair in scenes.windows(2) {
        if pair[1].day < pair[0].day {
            out.push(format!(
                "CONFLICT chronology: {} is day {} after {} is day {}",
                pair[1].id, pair[1].day, pair[0].id, pair[0].day
            ));
        }
    }
    let mut claims: BTreeMap<String, (String, String)> = BTreeMap::new();
    for n in notes
        .iter()
        .filter(|n| state(n) == "approved" && n["kind"] != "belief" && visible_record(n, scenes))
    {
        let subject = n["subject_id"]
            .as_str()
            .map(|id| format!("@{id}"))
            .unwrap_or_else(|| text(n, "subject").to_lowercase());
        let attribute = text(n, "attribute").to_lowercase();
        let key = if subject.is_empty() || attribute.is_empty() {
            continue;
        } else {
            format!("{subject}.{attribute}")
        };
        let value = {
            let v = text(n, "value");
            if v.is_empty() { text(n, "claim") } else { v }
        };
        if value.is_empty() {
            continue;
        }
        if let Some((prior, prior_sources)) = claims.get(&key) {
            if prior != &value {
                out.push(format!(
                    "CONFLICT {key}: `{prior}` ({prior_sources}) vs `{value}`{}",
                    source_suffix(n)
                ));
            }
        } else {
            claims.insert(key, (value, source_suffix(n)));
        }
    }
    for thread in threads
        .iter()
        .filter(|t| state(t) == "open" && visible_record(t, scenes))
    {
        out.push(format!(
            "OPEN THREAD: {}{}",
            label(thread),
            source_suffix(thread)
        ));
    }
    if out.is_empty() {
        "No continuity conflicts found; plans and proposals are not canon.".into()
    } else {
        out.join("\n")
    }
}

fn threads_report(threads: &[Value], scenes: &[&Scene]) -> String {
    cards("Threads", threads, scenes)
}
fn cards(title: &str, records: &[Value], scenes: &[&Scene]) -> String {
    let mut out = vec![format!("{title}:")];
    for r in records.iter().filter(|r| visible_record(r, scenes)) {
        out.push(format!("- {} ({}){}", label(r), state(r), source_suffix(r)));
        for beat in array(r, "beats") {
            out.push(format!(
                "    {} · {}",
                text(&beat, "scene"),
                text(&beat, "text")
            ));
        }
    }
    if out.len() == 1 {
        out.push("- None.".into());
    }
    out.join("\n")
}

fn pacing(root: &Path, scenes: &[&Scene], target: usize) -> Result<String> {
    let mut lengths = Vec::new();
    for scene in scenes {
        lengths.push(crate::words(&scene.read(root)?));
    }
    let total: usize = lengths.iter().sum();
    let longest = lengths.iter().copied().max().unwrap_or(0).max(1);
    let mut output = vec![format!(
        "{} scenes · {total} / {target} words",
        scenes.len()
    )];
    for (scene, count) in scenes.iter().zip(lengths) {
        let bar = "▰".repeat((count * 24).div_ceil(longest));
        output.push(format!(
            "{bar}  {count} · {} · {} · {}",
            scene.title, scene.pov, scene.status
        ));
    }
    Ok(output.join("\n"))
}

fn outline(scenes: &[&Scene], plans: &[Value], arcs: &[Value]) -> String {
    let mut out: Vec<String> = scenes
        .iter()
        .map(|s| format!("- {} · {} · {}: {}", s.chapter, s.id, s.title, s.summary))
        .collect();
    for plan in plans {
        out.push(format!(
            "PLAN (not canon): {} · {} ({}){}",
            label(plan),
            text(plan, "text"),
            state(plan),
            source_suffix(plan)
        ));
    }
    for arc in arcs {
        out.push(format!(
            "ARC: {} ({}){}",
            label(arc),
            state(arc),
            source_suffix(arc)
        ));
    }
    if out.is_empty() {
        "No outline entries.".into()
    } else {
        out.join("\n")
    }
}

/// Apply an author-supplied record to the editable notebook. Unknown keys are
/// preserved, including any worldbuilding fields added outside qt.
pub enum StoryEntry {
    Entity {
        id: String,
        kind: String,
        name: String,
        description: String,
        quote: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Relationship {
        from: String,
        label: String,
        to: String,
        quote: String,
    },
    Fact {
        subject: String,
        attribute: String,
        claim: String,
        known_by: String,
        quote: String,
        state: String,
    },
    Record {
        kind: String,
        subject: String,
        attribute: String,
        claim: String,
        known_by: String,
        quote: String,
        state: String,
    },
    Reveal {
        id: String,
        expected: Value,
        known_by: String,
        reader: bool,
    },
    Thread {
        title: String,
        state: String,
    },
    Beat {
        title: String,
        description: String,
    },
    Plan {
        title: String,
        description: String,
    },
}

fn named_records<'a>(
    notebook: &'a mut Value,
    key: &str,
    title: &str,
) -> Result<&'a mut Vec<Value>> {
    anyhow::ensure!(!title.trim().is_empty(), "Enter a name");
    notebook
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .with_context(|| format!("Expected a {key} array"))
}

impl StoryEntry {
    pub fn append(&self, before: &str, scene: &str) -> Result<String> {
        use anyhow::ensure;
        let mut notebook: Value = serde_json::from_str(before)?;
        match self {
            Self::Entity { .. } | Self::Rename { .. } | Self::Relationship { .. } => {
                entities::edit(self, &mut notebook, scene)?;
            }
            Self::Fact {
                subject,
                known_by,
                attribute,
                claim,
                quote,
                state,
            }
            | Self::Record {
                subject,
                known_by,
                attribute,
                claim,
                quote,
                state,
                ..
            } => {
                let kind = if let Self::Record { kind, .. } = self {
                    kind.as_str()
                } else {
                    "fact"
                };
                let mut fact = entities::link_fact(&notebook, subject.trim(), known_by, scene)?;
                let records = named_records(&mut notebook, "notes", subject)?;
                ensure!(!claim.trim().is_empty(), "Enter a claim");
                ensure!(
                    matches!(kind, "fact" | "belief" | "secret"),
                    "Use fact, belief or secret"
                );
                ensure!(
                    matches!(state.as_str(), "approved" | "proposed" | "rejected"),
                    "Use approved, proposed or rejected"
                );
                let mut suffix = records.len() + 1;
                let id = loop {
                    // A scene ID can already occupy all 128 portable bytes.
                    let mut id = format!("{scene}-{suffix}");
                    if id.len() > 128 {
                        id = format!("note-{suffix}");
                    }
                    if !records
                        .iter()
                        .any(|record| record.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    {
                        break id;
                    }
                    suffix += 1;
                };
                fact["id"] = json!(id);
                fact["kind"] = json!(kind);
                fact["attribute"] = json!(attribute);
                fact["claim"] = json!(claim);
                fact["sources"] = json!([{"scene":scene,"quote":quote}]);
                fact["state"] = json!(state);
                records.push(fact);
            }
            Self::Reveal {
                id,
                expected,
                known_by,
                reader,
            } => {
                ensure!(
                    *reader || !known_by.trim().is_empty(),
                    "Choose reader or a character"
                );
                let additions = entities::link_fact(&notebook, "", known_by, scene)?;
                let records = named_records(&mut notebook, "notes", id)?;
                let matching = records
                    .iter()
                    .filter(|record| record.get("id").and_then(Value::as_str) == Some(id))
                    .count();
                ensure!(matching == 1, "Note ID `{id}` is missing or ambiguous");
                let record = records
                    .iter_mut()
                    .find(|record| record.get("id").and_then(Value::as_str) == Some(id))
                    .with_context(|| format!("Unknown note `{id}`"))?;
                ensure!(
                    record == expected,
                    "The selected note changed. Refresh and try again."
                );
                let object = record.as_object_mut().context("Invalid note")?;
                if *reader {
                    let reader_at = object
                        .entry("reader_at")
                        .or_insert_with(|| json!([]))
                        .as_array_mut()
                        .context("Invalid reader_at")?;
                    if !reader_at.iter().any(|value| value.as_str() == Some(scene)) {
                        reader_at.push(json!(scene));
                    }
                }
                let known_by = object
                    .entry("known_by")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .context("Invalid known_by")?;
                for holder in array(&additions, "known_by") {
                    if !known_by.contains(&holder) {
                        known_by.push(holder);
                    }
                }
            }
            Self::Thread { title, state } => {
                let title = title.trim();
                let records = named_records(&mut notebook, "threads", title)?;
                let matches: Vec<_> = records
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        item["title"] == title && item.get("route_condition").is_none()
                    })
                    .map(|(index, _)| index)
                    .collect();
                anyhow::ensure!(matches.len() <= 1, "Ambiguous global record title");
                let existing = matches.first().map(|&index| &mut records[index]);
                match (existing, state.trim()) {
                    (None, "open") => records.push(json!({
                        "title":title,"state":"open","opened_scene":scene,"sources":[{"scene":scene}]
                    })),
                    (Some(record), "resolved") => {
                        record["state"] = json!("resolved");
                        record["resolved_scene"] = json!(scene);
                    }
                    _ => bail!("Use open with a new name, or resolved with an existing thread name"),
                }
            }
            Self::Beat { title, description } => {
                let title = title.trim();
                let records = named_records(&mut notebook, "arcs", title)?;
                let matches: Vec<_> = records
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        item["title"] == title && item.get("route_condition").is_none()
                    })
                    .map(|(index, _)| index)
                    .collect();
                anyhow::ensure!(matches.len() <= 1, "Ambiguous global record title");
                let existing = matches.first().map(|&index| &mut records[index]);
                let beat = json!({"scene":scene,"text":description});
                if let Some(record) = existing {
                    record["beats"]
                        .as_array_mut()
                        .context("Invalid arc beats")?
                        .push(beat);
                } else {
                    records.push(
                        json!({"title":title,"state":"active","opened_scene":scene,"beats":[beat]}),
                    );
                }
            }
            Self::Plan { title, description } => {
                let title = title.trim();
                named_records(&mut notebook, "plans", title)?.push(json!({
                    "title":title,"state":"planned","scene":scene,"text":description
                }));
            }
        }
        Ok(serde_json::to_string_pretty(&notebook)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn scene(id: &str, day: i32) -> Scene {
        Scene {
            file: None,
            id: id.into(),
            title: id.into(),
            chapter: "1".into(),
            pov: "Ava".into(),
            day,
            location: "Dock".into(),
            status: "complete".into(),
            summary: format!("{id} summary"),
        }
    }
    fn book() -> Book {
        Book {
            title: "Test".into(),
            target: 100,
            scenes: vec![scene("one", 2), scene("two", 1)],
            ..Book::default()
        }
    }

    #[test]
    fn profile_separates_proposal_from_approved_knowledge() -> Result<()> {
        let dir = tempdir()?;
        let book = Book::create(dir.path(), "Book")?;
        let note = StoryEntry::Fact {
            subject: "Ava".into(),
            attribute: "Origin".into(),
            claim: "Docks".into(),
            known_by: "Ava".into(),
            quote: String::new(),
            state: "proposed".into(),
        };
        let data = note.append(&starter_notes(), &book.scenes[0].id)?;
        fs::write(dir.path().join(NOTES_PATH), data)?;
        assert!(report(dir.path(), &book, "profile", "Ava", None)?.contains("Docks (proposed)"));
        assert!(!report(dir.path(), &book, "character", "Ava", None)?.contains("Docks"));
        Ok(())
    }

    #[test]
    fn beliefs_and_secrets_use_the_fact_knowledge_shape() -> Result<()> {
        let belief = StoryEntry::Record {
            kind: "belief".into(),
            subject: "Ava".into(),
            attribute: "Suspicion".into(),
            claim: "The key is cursed".into(),
            known_by: "Ava".into(),
            quote: String::new(),
            state: "proposed".into(),
        }
        .append(&starter_notes(), "one")?;
        let secret = StoryEntry::Record {
            kind: "secret".into(),
            subject: "Bea".into(),
            attribute: String::new(),
            claim: "Has the key".into(),
            known_by: "Bea".into(),
            quote: String::new(),
            state: "approved".into(),
        }
        .append(&belief, "two")?;
        let notes: Value = serde_json::from_str(&secret)?;
        assert_eq!(notes["notes"][0]["kind"], "belief");
        assert_eq!(notes["notes"][1]["kind"], "secret");
        assert_eq!(
            notes["notes"][0]["known_by"][0],
            json!({"character":"Ava","scene":"one"})
        );
        assert_eq!(
            notes["notes"][1]["known_by"][0],
            json!({"character":"Bea","scene":"two"})
        );
        Ok(())
    }

    #[test]
    fn reveal_preserves_unknown_fields_and_rejects_stale_or_ambiguous_records() -> Result<()> {
        let before = r#"{"notes":[{"id":"one-1","kind":"secret","claim":"Key","state":"approved","sources":[{"scene":"one"}],"custom":{"keep":true}}]}"#;
        let expected: Value = serde_json::from_str(before)?;
        let entry = StoryEntry::Reveal {
            id: "one-1".into(),
            expected: expected["notes"][0].clone(),
            known_by: "Ava".into(),
            reader: true,
        };
        let after = entry.append(before, "two")?;
        let notes: Value = serde_json::from_str(&after)?;
        assert_eq!(notes["notes"][0]["custom"], json!({"keep":true}));
        assert_eq!(notes["notes"][0]["reader_at"], json!(["two"]));
        assert_eq!(
            notes["notes"][0]["known_by"][0],
            json!({"character":"Ava","scene":"two"})
        );

        let stale = StoryEntry::Reveal {
            id: "one-1".into(),
            expected: json!({}),
            known_by: "Ava".into(),
            reader: true,
        };
        assert!(stale.append(before, "two").is_err());
        let duplicate = json!({"notes":[expected["notes"][0],{"id":"one-1"}]});
        assert!(entry.append(&duplicate.to_string(), "two").is_err());
        Ok(())
    }

    #[test]
    fn character_respects_inclusive_scene_boundary() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("story")).unwrap();
        fs::write(temp.path().join(NOTES_PATH), r#"{"notes":[{"subject":"Ava","claim":"has the key","state":"approved","sources":[{"scene":"two"}],"known_by":[{"character":"Ava","scene":"two"}]}]}"#).unwrap();
        let rendered = report(temp.path(), &book(), "character", "Ava", Some("one")).unwrap();
        assert!(!rendered.contains("has the key"));
        let rendered = report(temp.path(), &book(), "character", "Ava", Some("two")).unwrap();
        assert!(rendered.contains("has the key"));
    }

    #[test]
    fn a_fact_about_a_character_is_not_their_knowledge() {
        let scenes = book();
        let notes = json!({"notes":[{"state":"approved","subject":"Ava","claim":"is adopted","sources":[{"scene":"one"}],"known_by":[{"character":"Ava","scene":"two"}]}]});
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("story")).unwrap();
        fs::write(temp.path().join(NOTES_PATH), notes.to_string()).unwrap();
        assert!(
            !report(temp.path(), &scenes, "character", "Ava", Some("one"))
                .unwrap()
                .contains("adopted")
        );
        assert!(
            report(temp.path(), &scenes, "bible", "Ava", Some("one"))
                .unwrap()
                .contains("adopted")
        );
    }

    #[test]
    fn bible_knowledge_uses_character_ids_and_does_not_leak_future_evidence() -> Result<()> {
        let book = Book {
            title: "Knowledge".into(),
            scenes: vec![scene("one", 1), scene("two", 2)],
            ..Book::default()
        };
        let bible = Bible::parse(
            json!({
                "entities": [
                    {"id": "ava", "name": "Ava", "kind": "character"},
                    {"id":"other","name":"Ava","kind":"character"},
                    {"id":"future","name":"Future","kind":"location","sources":[{"scene":"two"}]},
                    {"id": "dock", "name": "Dock", "kind": "location"}
                ],
                "notes": [
                    {"kind": "fact", "claim": "the key is brass", "state": "approved",
                     "sources": [{"scene": "one"}],
                     "known_by": [{"character": "Ava", "character_id": "ava", "scene": "one"}]},
                    {"kind": "secret", "claim": "the tunnel exists", "state": "approved",
                     "sources": [{"scene": "one"}, {"scene": "two"}],
                     "known_by": [{"character": "Ava", "character_id": "ava", "scene": "one"}]},
                    {"claim": "future discovery", "state": "approved",
                     "sources": [{"scene": "two"}],
                     "known_by": [{"character": "Ava", "character_id": "ava", "scene": "two"}]},
                    {"claim": "name match only", "state": "approved",
                     "sources": [{"scene": "one"}],
                     "known_by": [{"character": "Ava", "character_id": "other", "scene": "one"}]},
                    {"subject_id":"future","claim":"later location", "state":"approved",
                     "known_by":[{"character_id":"ava","scene":"one"}]},
                    {"claim": "draft", "state": "proposed",
                     "sources": [{"scene": "one"}],
                     "known_by": [{"character": "Ava", "character_id": "ava", "scene": "one"}]}
                ]
            })
            .to_string(),
        )?;

        let facts = bible.knowledge(&book, "ava", "one")?;
        assert_eq!(
            facts,
            vec![
                KnowledgeFact {
                    text: "Truth · the key is brass".into(),
                    learned: "one".into(),
                    sources: vec!["one".into()],
                },
                KnowledgeFact {
                    text: "Secret · the tunnel exists".into(),
                    learned: "one".into(),
                    sources: vec!["one".into()],
                },
            ]
        );
        assert!(bible.knowledge(&book, "missing", "one").is_err());
        assert!(bible.knowledge(&book, "dock", "one").is_err());
        assert!(bible.knowledge(&book, "ava", "missing").is_err());
        Ok(())
    }

    #[test]
    fn route_knowledge_follows_split_merge_and_backtrack_without_leaking_evidence() -> Result<()> {
        let temp = tempdir()?;
        let book = Book {
            title: "Routes".into(),
            scenes: ["start", "left", "right", "merge"]
                .into_iter()
                .enumerate()
                .map(|(day, id)| scene(id, day as i32))
                .collect(),
            ..Book::default()
        };
        fs::create_dir_all(temp.path().join("story"))?;
        fs::write(
            temp.path().join(NOTES_PATH),
            r#"{
                "entities":[{"id":"ava","name":"Ava","kind":"character"},
                            {"id":"hideout","name":"Hidden cave","kind":"location","sources":[{"scene":"right"}]}],
                "notes":[
                    {"subject_id":"hideout","claim":"has a tunnel","state":"approved",
                     "sources":[{"scene":"left"}],"known_by":[{"character":"Ava","scene":"left"}]},
                    {"subject":"the password","claim":"is cedar","state":"approved",
                     "sources":[{"scene":"left"}],
                     "known_by":[{"character":"Old Ava","character_id":"ava","scene":"left"}]},
                    {"subject":"the ferry","claim":"leaves at dawn","state":"approved",
                     "sources":[{"scene":"right"}],
                     "known_by":[{"character":"Ava","scene":"right"}]},
                    {"subject":"the lock","claim":"is sealed","state":"approved",
                     "sources":[{"scene":"right"}],
                     "known_by":[{"character":"Ava","scene":"left"}]},
                    {"subject":"draft","claim":"must stay hidden","state":"proposed",
                     "sources":[{"scene":"left"}],
                     "known_by":[{"character":"Ava","scene":"left"}]}
                ]
            }"#,
        )?;
        let route = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();

        let left_merge = route_knowledge(
            temp.path(),
            &book,
            &route(&["start", "left", "merge"]),
            "Ava",
        )?;
        assert!(left_merge.contains("password") && left_merge.contains("evidence: left"));
        assert!(!left_merge.contains("ferry") && !left_merge.contains("right"));
        assert!(!left_merge.contains("tunnel") && !left_merge.contains("draft"));
        assert!(!left_merge.contains("sealed")); // Discovery without route evidence is hidden.

        let after_loop = route_knowledge(
            temp.path(),
            &book,
            &route(&["start", "left", "start", "right", "merge"]),
            "Ava",
        )?;
        assert!(after_loop.contains("password") && after_loop.contains("ferry"));
        assert!(after_loop.contains("sealed"));

        let right_merge = route_knowledge(
            temp.path(),
            &book,
            &route(&["start", "right", "merge"]),
            "Ava",
        )?;
        assert!(right_merge.contains("ferry") && !right_merge.contains("password"));
        assert!(!right_merge.contains("left") && !right_merge.contains("draft"));

        let linked = route_knowledge(
            temp.path(),
            &book,
            &route(&["start", "left", "merge"]),
            "@ava",
        )?;
        assert!(linked.contains("password") && !linked.contains("ferry"));
        Ok(())
    }

    #[test]
    fn route_knowledge_requires_an_id_for_duplicate_character_names() -> Result<()> {
        let temp = tempdir()?;
        let book = Book {
            title: "Duplicates".into(),
            scenes: vec![scene("one", 1)],
            ..Book::default()
        };
        fs::create_dir_all(temp.path().join("story"))?;
        fs::write(
            temp.path().join(NOTES_PATH),
            r#"{"entities":[
                {"id":"ava-one","name":"Ava","kind":"character"},
                {"id":"ava-two","name":"Ava","kind":"character"}],
                "notes":[{"subject":"key","claim":"is brass","state":"approved",
                "sources":[{"scene":"one"}],
                "known_by":[{"character":"Ava","character_id":"ava-one","scene":"one"}]}]}"#,
        )?;
        let route = vec!["one".to_owned()];
        assert!(
            route_knowledge(temp.path(), &book, &route, "Ava")
                .unwrap_err()
                .to_string()
                .contains("Use @ID")
        );
        assert!(route_knowledge(temp.path(), &book, &route, "@ava-one")?.contains("brass"));
        Ok(())
    }

    #[test]
    fn continuity_reports_day_and_fact_conflicts() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("story")).unwrap();
        fs::write(temp.path().join(NOTES_PATH), r#"{"notes":[{"subject":"Ava","attribute":"eye colour","claim":"blue","state":"approved"},{"subject":"Ava","attribute":"eye colour","claim":"green","state":"approved"}]}"#).unwrap();
        let rendered = report(temp.path(), &book(), "continuity", "", None).unwrap();
        assert!(rendered.contains("chronology"));
        assert!(rendered.contains("eye colour"));
    }

    #[test]
    fn cutoff_hides_future_thread_resolution_and_sources() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("story")).unwrap();
        fs::write(
            temp.path().join(NOTES_PATH),
            r#"{"threads":[{"title":"The letter","state":"resolved","opened_scene":"one","resolved_scene":"two","sources":[{"scene":"one"},{"scene":"two"}]}]}"#,
        )
        .unwrap();
        let rendered = report(temp.path(), &book(), "threads", "", Some("one")).unwrap();
        let notebook =
            Bible::parse(fs::read_to_string(temp.path().join(NOTES_PATH)).unwrap()).unwrap();
        assert_eq!(
            notebook.open_threads(&book(), "one").unwrap(),
            ["The letter"]
        );
        assert!(notebook.open_threads(&book(), "two").unwrap().is_empty());
        assert!(rendered.contains("(open)"));
        assert!(!rendered.contains("two"));
    }
}

#[cfg(test)]
mod global_record_scope_tests {
    use super::*;

    #[test]
    fn global_commands_leave_same_title_route_records_untouched() -> Result<()> {
        let before = json!({
            "arcs":[
                {"title":"Escape","route_condition":{"flag":"north"},"beats":[{"text":"private"}]},
                {"title":"Escape","beats":[],"extra":42}
            ],
            "threads":[
                {"title":"Letter","route_condition":{"flag":"north"},"state":"open"},
                {"title":"Letter","state":"open","extra":42}
            ]
        });
        let beat = StoryEntry::Beat {
            title: "Escape".into(),
            description: "Turn".into(),
        };
        let after = beat.append(&before.to_string(), "s2")?;
        let after: Value = serde_json::from_str(&after)?;
        assert_eq!(after["arcs"][0], before["arcs"][0]);
        assert_eq!(after["arcs"][1]["beats"][0]["text"], "Turn");
        assert_eq!(after["arcs"][1]["extra"], 42);
        let resolve = StoryEntry::Thread {
            title: "Letter".into(),
            state: "resolved".into(),
        };
        let after: Value = serde_json::from_str(&resolve.append(&after.to_string(), "s2")?)?;
        assert_eq!(after["threads"][0], before["threads"][0]);
        assert_eq!(after["threads"][1]["resolved_scene"], "s2");
        let mut duplicate = before;
        duplicate["arcs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"title":"Escape","beats":[]}));
        duplicate["threads"]
            .as_array_mut()
            .unwrap()
            .push(json!({"title":"Letter","state":"open"}));
        assert!(beat.append(&duplicate.to_string(), "s2").is_err());
        assert!(resolve.append(&duplicate.to_string(), "s2").is_err());
        Ok(())
    }
}
