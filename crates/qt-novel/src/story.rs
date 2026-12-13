//! Project-local story notes and the read-only reports built from them.
//!
//! `story/notes.json` deliberately remains ordinary JSON.  It is small enough to edit by
//! hand and every assertion carries a scene source, so generated prose never becomes the
//! only record of where a fact came from.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

use crate::{Book, Scene};

const NOTES_PATH: &str = "story/notes.json";

/// The initial, editable story notebook.  `state` is one of `proposed`, `approved`, or
/// `rejected`; only approved notes are treated as established by continuity reports.
pub fn starter_notes() -> String {
    serde_json::to_string_pretty(&json!({
        "schema": 1,
        "notes": [],
        "threads": [],
        "arcs": [],
        "plans": [],
        "_schema": {
            "note": {
                "id": "unique-id",
                "kind": "fact|character|location|event|question",
                "subject": "who or what this concerns",
                "attribute": "the specific property claimed (for example eye_colour)",
                "claim": "the established statement",
                "state": "proposed|approved|rejected",
                "sources": [{"scene": "scene-id", "quote": "optional supporting text"}],
                "known_by": [{"character": "Name", "scene": "scene-id"}],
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
        let query = query.trim().to_lowercase();

        let heading = format!("{} — {}", book.title, view);
        let body = match view {
            "search" => {
                let notebook = optional_notes(root)?;
                search(
                    self,
                    root,
                    &scenes,
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &query,
                )?
            }
            "bible" => {
                let notebook = load_notes(root)?;
                bible(
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &query,
                    &scenes,
                )
            }
            "profile" => {
                let notebook = load_notes(root)?;
                let notes = visible_records(&array(&notebook, "notes"), &scenes);
                let mut lines = vec![format!("Profile for {query}")];
                for note in notes
                    .iter()
                    .filter(|n| text(n, "subject").to_lowercase() == query)
                {
                    lines.push(format!(
                        "{} ({}){}",
                        label(note),
                        state(note),
                        source_suffix(note)
                    ));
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
                let notebook = load_notes(root)?;
                character(
                    &visible_records(&array(&notebook, "notes"), &scenes),
                    &query,
                    &scenes,
                )
            }
            "timeline" => timeline(&scenes),
            "continuity" => {
                let notebook = load_notes(root)?;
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

fn bible(notes: &[Value], query: &str, scenes: &[&Scene]) -> String {
    let mut out =
        vec!["Established facts (approved); proposals remain explicitly labelled.".into()];
    for n in notes
        .iter()
        .filter(|n| visible_record(n, scenes) && matches(n, query))
    {
        out.push(format!("- {} ({}){}", label(n), state(n), source_suffix(n)));
        for source in array(n, "sources") {
            let quote = text(&source, "quote");
            if !quote.is_empty() {
                out.push(format!("    “{quote}”"));
            }
        }
    }
    if out.len() == 1 {
        out.push("- No matching notes.".into());
    }
    out.join("\n")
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
        if let Some(learned) = array(note, "known_by")
            .iter()
            .filter(|k| text(k, "character").to_lowercase() == query)
            .filter_map(|k| ids.iter().position(|id| *id == text(k, "scene")))
            .min()
        {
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
        .filter(|n| state(n) == "approved" && visible_record(n, scenes))
    {
        let subject = text(n, "subject").to_lowercase();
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
    Fact {
        subject: String,
        attribute: String,
        claim: String,
        known_by: String,
        quote: String,
        state: String,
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

impl StoryEntry {
    pub fn append(&self, before: &str, scene: &str) -> Result<String> {
        use anyhow::ensure;
        let mut notebook: Value = serde_json::from_str(before)?;
        let (key, title) = match self {
            Self::Fact { subject, .. } => ("notes", subject),
            Self::Thread { title, .. } => ("threads", title),
            Self::Beat { title, .. } => ("arcs", title),
            Self::Plan { title, .. } => ("plans", title),
        };
        let title = title.trim();
        ensure!(!title.is_empty(), "Enter a name");
        let records = notebook
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .with_context(|| format!("Expected a {key} array"))?;
        let existing = records.iter_mut().find(|item| item["title"] == title);
        match self {
            Self::Fact {
                attribute,
                claim,
                known_by,
                quote,
                state,
                ..
            } => {
                ensure!(!claim.trim().is_empty(), "Enter a claim");
                ensure!(
                    matches!(state.as_str(), "approved" | "proposed" | "rejected"),
                    "Use approved, proposed or rejected"
                );
                let knowledge = known_by
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|name| json!({"character":name,"scene":scene}))
                    .collect::<Vec<_>>();
                records.push(json!({
                    "id":format!("{}-{}",scene,records.len()+1),
                    "kind":"fact","subject":title,"attribute":attribute,"claim":claim,
                    "known_by":knowledge,"sources":[{"scene":scene,"quote":quote}],"state":state
                }));
            }
            Self::Thread { state, .. } => match (existing, state.trim()) {
                (None, "open") => records.push(json!({
                    "title":title,"state":"open","opened_scene":scene,"sources":[{"scene":scene}]
                })),
                (Some(record), "resolved") => {
                    record["state"] = json!("resolved");
                    record["resolved_scene"] = json!(scene);
                }
                _ => bail!("Use open with a new name, or resolved with an existing thread name"),
            },
            Self::Beat { description, .. } => {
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
            Self::Plan { description, .. } => records.push(json!({
                "title":title,"state":"planned","scene":scene,"text":description
            })),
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
        assert!(rendered.contains("(open)"));
        assert!(!rendered.contains("two"));
    }
}
