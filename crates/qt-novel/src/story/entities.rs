//! ID links are explicit. Never infer an identity from an old free-text name.
use super::*;
use anyhow::ensure;

fn entries<'a>(data: &'a Value, key: &str) -> Result<&'a [Value]> {
    match data.get(key) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .with_context(|| format!("Expected a {key} array")),
    }
}

pub(crate) fn entity_map(data: &Value) -> Result<BTreeMap<&str, &Value>> {
    let mut map = BTreeMap::new();
    for entity in entries(data, "entities")? {
        let id = entity["id"].as_str().context("Missing bible entry ID")?;
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "Use 1–128 ASCII letters, digits, - or _ for a bible entry ID"
        );
        ensure!(
            !text(entity, "name").trim().is_empty(),
            "Enter a name for {id}"
        );
        ensure!(
            map.insert(id, entity).is_none(),
            "Duplicate bible entry ID: {id}"
        );
    }
    Ok(map)
}

fn linked<'a>(map: &BTreeMap<&str, &'a Value>, id: &str) -> Result<&'a Value> {
    map.get(id)
        .copied()
        .with_context(|| format!("Unknown bible entry: {id}"))
}

pub(super) fn bare_id(input: &str) -> &str {
    let input = input.trim();
    input.strip_prefix('@').unwrap_or(input)
}

pub(super) fn edit(entry: &StoryEntry, data: &mut Value, scene: &str) -> Result<()> {
    let map = entity_map(data)?;
    let (key, record) = match entry {
        StoryEntry::Entity {
            id,
            kind,
            name,
            description,
            quote,
        } => {
            let kind = kind.trim();
            ensure!(
                matches!(
                    kind,
                    "character" | "location" | "object" | "organisation" | "world"
                ),
                "Use character, location, object, organisation or world"
            );
            (
                "entities",
                json!({"id":id.trim(),"name":name.trim(),"kind":kind,"description":description.trim(),
                "sources":[{"scene":scene,"quote":quote}]}),
            )
        }
        StoryEntry::Rename { id, name } => {
            ensure!(!name.trim().is_empty(), "Enter a name");
            let id = bare_id(id);
            linked(&map, id)?;
            let record = data["entities"]
                .as_array_mut()
                .context("Expected entities")?
                .iter_mut()
                .find(|e| e["id"] == id)
                .context("Unknown bible entry")?;
            record["name"] = json!(name.trim());
            return Ok(());
        }
        StoryEntry::Relationship {
            from,
            label,
            to,
            quote,
        } => {
            let (from, to) = (bare_id(from), bare_id(to));
            linked(&map, from)?;
            linked(&map, to)?;
            ensure!(!label.trim().is_empty(), "Enter a relationship");
            (
                "relationships",
                json!({"from":from,"label":label.trim(),"to":to,"state":"proposed",
                "sources":[{"scene":scene,"quote":quote}]}),
            )
        }
        _ => bail!("Expected a bible edit"),
    };
    data.as_object_mut()
        .context("Expected a notebook object")?
        .entry(key)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .with_context(|| format!("Expected a {key} array"))?
        .push(record);
    entity_map(data)?;
    Ok(())
}

pub(super) fn link_fact(data: &Value, subject: &str, known_by: &str, scene: &str) -> Result<Value> {
    let map = entity_map(data)?;
    let mut fact = json!({"subject":subject});
    if let Some(id) = subject.strip_prefix('@') {
        linked(&map, id)?;
        fact["subject_id"] = json!(id);
    }
    let mut knowledge = Vec::new();
    for name in known_by.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let mut item = json!({"character":name,"scene":scene});
        if let Some(id) = name.strip_prefix('@') {
            ensure!(
                linked(&map, id)?["kind"] == "character",
                "{id} is not a character"
            );
            item["character_id"] = json!(id);
        }
        knowledge.push(item);
    }
    fact["known_by"] = json!(knowledge);
    Ok(fact)
}

/// Resolve names for display only. The original document remains the save source.
pub fn resolved_notes(before: &str) -> Result<Value> {
    let mut data = serde_json::from_str(before)?;
    resolve(&mut data, None)?;
    Ok(data)
}

pub(super) fn resolve(data: &mut Value, scenes: Option<&[&Scene]>) -> Result<()> {
    let map = entity_map(data)?;
    let visible = |entity: &Value| scenes.is_none_or(|s| visible_record(entity, s));
    let mut notes = Vec::new();
    for mut note in array(data, "notes") {
        if let Some(id) = note["subject_id"].as_str() {
            let entity = linked(&map, id)?;
            if !visible(entity) {
                continue;
            }
            note["subject"] = entity["name"].clone();
        }
        if let Some(known) = note.get_mut("known_by").and_then(Value::as_array_mut) {
            for item in known.iter_mut() {
                if let Some(id) = item["character_id"].as_str() {
                    let entity = linked(&map, id)?;
                    if visible(entity) {
                        item["character"] = entity["name"].clone();
                    } else {
                        *item = Value::Null;
                    }
                }
            }
            known.retain(|v| !v.is_null());
        }
        notes.push(note);
    }
    if data.get("notes").is_some() {
        ensure!(data["notes"].is_array(), "Expected a notes array");
        data["notes"] = Value::Array(notes);
    }
    Ok(())
}

pub(super) fn directory(data: &Value, scenes: &[&Scene], query: &str) -> Result<String> {
    let map = entity_map(data)?;
    let mut lines = Vec::new();
    let mut add = |line: String, record: &Value| {
        let mut line = format!("- {line}{}", source_suffix(record));
        for source in array(record, "sources") {
            let quote = text(&source, "quote");
            if !quote.is_empty() {
                line.push_str(&format!("\n    “{quote}”"));
            }
        }
        if line.to_lowercase().contains(query) {
            lines.push(line);
        }
    };
    for entry in visible_records(entries(data, "entities")?, scenes) {
        add(
            format!(
                "{} (@{}, {}) {}",
                text(&entry, "name"),
                text(&entry, "id"),
                text(&entry, "kind"),
                text(&entry, "description")
            ),
            &entry,
        );
    }
    for link in visible_records(entries(data, "relationships")?, scenes) {
        let from = linked(&map, &text(&link, "from"))?;
        let to = linked(&map, &text(&link, "to"))?;
        if visible_record(from, scenes) && visible_record(to, scenes) {
            add(
                format!(
                    "{} (@{}) → {} → {} (@{}) ({})",
                    text(from, "name"),
                    text(from, "id"),
                    text(&link, "label"),
                    text(to, "name"),
                    text(to, "id"),
                    state(&link)
                ),
                &link,
            );
        }
    }
    Ok(if lines.is_empty() {
        String::new()
    } else {
        format!("Bible entries and relationships\n{}\n\n", lines.join("\n"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn entity(id: &str, name: &str, kind: &str) -> StoryEntry {
        StoryEntry::Entity {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            description: String::new(),
            quote: String::new(),
        }
    }

    #[test]
    fn links_survive_rename_restore_and_scene_cutoffs() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let mut book = Book::create(root, "Mystery")?;
        book.add_scene(root, "Discovery")?;
        let first = &book.scenes[0].id;
        let second = &book.scenes[1].id;
        let path = root.join(NOTES_PATH);
        let before = fs::read(crate::compile(root, &book, "md")?)?;
        let old =
            r#"{"schema":1,"notes":[{"subject":"Ada","claim":"legacy","custom":42}],"extra":true}"#;
        let data = entity("a", "Ada", "character").append(old, first)?;
        let data = entity("desk", "Desk", "object").append(&data, second)?;
        let data = StoryEntry::Relationship {
            from: "@a".into(),
            label: "owns".into(),
            to: "desk".into(),
            quote: "Her desk".into(),
        }
        .append(&data, second)?;
        let data = StoryEntry::Fact {
            subject: "@desk".into(),
            attribute: "contents".into(),
            claim: "letter".into(),
            known_by: "@a".into(),
            quote: "Sealed".into(),
            state: "approved".into(),
        }
        .append(&data, second)?;
        fs::write(&path, &data)?;
        let snapshot = book.create_snapshot(root, "Before rename")?;
        let after = StoryEntry::Rename {
            id: "a".into(),
            name: "Eve".into(),
        }
        .append(&data, second)?;
        let saved: Value = serde_json::from_str(&after)?;
        assert_eq!(saved["notes"][0]["subject"], "Ada");
        assert_eq!(saved["notes"][0]["custom"], 42);
        assert_eq!(saved["extra"], true);
        assert_eq!(saved["notes"][1]["known_by"][0]["character_id"], "a");
        fs::write(&path, &after)?;
        assert_eq!(before, fs::read(crate::compile(root, &book, "md")?)?);
        let early = report(root, &book, "bible", "", Some(first))?;
        assert!(!early.contains("Desk") && !early.contains("letter") && !early.contains("owns"));
        let full = report(root, &book, "bible", "", None)?;
        assert!(
            full.contains("Eve (@a) → owns → Desk (@desk)")
                && full.contains("Her desk")
                && full.contains(second)
        );
        assert!(report(root, &book, "character", "Eve", None)?.contains("letter"));
        assert!(report(root, &book, "character", "@a", None)?.contains("letter"));
        assert!(!report(root, &book, "character", "Ada", None)?.contains("letter"));
        let draft = book.create_alternate(root, "Revision")?;
        Book::restore_snapshot(root, &snapshot.id)?;
        assert_eq!(fs::read_to_string(&path)?, data);
        assert_eq!(
            fs::read_to_string(root.join(".qt/alternates").join(draft.id).join(NOTES_PATH))?,
            after
        );
        Ok(())
    }

    #[test]
    fn broken_bible_links_do_not_disable_prose_search() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let book = Book::create(root, "Mystery")?;
        fs::write(root.join(book.scenes[0].path()), "A brass key")?;
        fs::write(
            root.join(NOTES_PATH),
            r#"{"notes":[{"subject_id":"missing"}]}"#,
        )?;
        assert!(report(root, &book, "bible", "", None).is_err());
        assert!(report(root, &book, "search", "brass", None)?.contains("A brass key"));
        Ok(())
    }

    #[test]
    fn same_name_does_not_merge_linked_knowledge_or_conflicts() -> Result<()> {
        let temp = tempdir()?;
        let root = temp.path();
        let book = Book::create(root, "Twins")?;
        let scene = &book.scenes[0].id;
        let mut notes = starter_notes();
        for (id, claim) in [("A", "red"), ("a", "blue")] {
            notes = entity(id, "Sam", "character").append(&notes, scene)?;
            notes = StoryEntry::Fact {
                subject: format!("@{id}"),
                attribute: "hat".into(),
                claim: claim.into(),
                known_by: format!("@{id}"),
                quote: String::new(),
                state: "approved".into(),
            }
            .append(&notes, scene)?;
        }
        fs::write(root.join(NOTES_PATH), notes)?;
        let view = report(root, &book, "profile", "@A", None)?;
        assert!(view.contains("red") && !view.contains("blue"));
        assert!(!report(root, &book, "continuity", "", None)?.contains("CONFLICT"));
        Ok(())
    }

    #[test]
    fn reject_duplicate_ids_dangling_links_and_noncharacter_knowledge() -> Result<()> {
        let data = entity("key", "Key", "object").append(&starter_notes(), "one")?;
        assert!(
            entity("key", "Other", "world")
                .append(&data, "one")
                .is_err()
        );
        assert!(
            StoryEntry::Relationship {
                from: "key".into(),
                to: "missing".into(),
                label: "opens".into(),
                quote: String::new()
            }
            .append(&data, "one")
            .is_err()
        );
        assert!(
            StoryEntry::Fact {
                subject: "@key".into(),
                attribute: "metal".into(),
                claim: "brass".into(),
                known_by: "@key".into(),
                quote: String::new(),
                state: "approved".into()
            }
            .append(&data, "one")
            .is_err()
        );
        Ok(())
    }
}
