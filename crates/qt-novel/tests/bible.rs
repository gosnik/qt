use anyhow::Result;
use qt_novel::{Bible, BibleChange, Standing, StoryEntry};
use serde_json::{Value, json};

fn notebook() -> String {
    json!({
        "schema": 1,
        "unknown_top_level": {"keep": true},
        "entities": [
            {
                "id": "ava",
                "name": "Ava",
                "kind": "character",
                "description": "A courier",
                "sources": [{"scene": "scene-1", "quote": "Ava ran."}],
                "custom_entity_field": "unchanged"
            },
            {
                "id": "relic",
                "name": "Relic",
                "kind": "object",
                "sources": [{"scene": "scene-1", "quote": "The relic gleamed."}]
            },
            {
                "id": "mara",
                "name": "Mara",
                "kind": "character"
            }
        ],
        "relationships": [
            {
                "from": "ava",
                "label": "carries",
                "to": "relic",
                "sources": [{"scene": "scene-1", "quote": "Ava hid the relic."}],
                "legacy_link_field": 7
            },
            {
                "from": "mara",
                "label": "seeks",
                "to": "relic",
                "state": "approved",
                "sources": [{"scene": "scene-2", "quote": "Mara searched."}],
                "unrelated_link_field": "keep"
            }
        ],
        "notes": [
            {
                "id": "fact-1",
                "kind": "fact",
                "subject": "Ava",
                "claim": "grew up in the harbor",
                "state": "approved",
                "sources": [{"scene": "scene-1", "quote": "Harbor-born."}],
                "legacy_fact_field": ["keep"]
            }
        ]
    })
    .to_string()
}

fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn legacy_links_default_to_proposed_and_follow_review_lifecycle() -> Result<()> {
    let bible = Bible::parse(notebook())?;
    assert_eq!(bible.links[0].state, Standing::Proposed);
    assert_eq!(bible.links[0].sources[0].scene, "scene-1");
    assert_eq!(bible.links[0].sources[0].quote, "Ava hid the relic.");

    let approved = bible.changed(BibleChange::Review {
        index: 0,
        state: Standing::Approved,
    })?;
    let approved_bible = Bible::parse(approved)?;
    assert_eq!(approved_bible.links[0].state, Standing::Approved);
    assert!(
        approved_bible
            .changed(BibleChange::Review {
                index: 0,
                state: Standing::Rejected,
            })
            .unwrap_err()
            .to_string()
            .contains("Reopen")
    );

    let reopened = approved_bible.changed(BibleChange::Review {
        index: 0,
        state: Standing::Proposed,
    })?;
    let reopened_bible = Bible::parse(reopened)?;
    assert_eq!(reopened_bible.links[0].state, Standing::Proposed);
    let rejected = reopened_bible.changed(BibleChange::Review {
        index: 0,
        state: Standing::Rejected,
    })?;
    assert_eq!(Bible::parse(rejected)?.links[0].state, Standing::Rejected);
    Ok(())
}

#[test]
fn semantic_link_edits_reopen_review_without_touching_other_records() -> Result<()> {
    let proposed = Bible::parse(notebook())?;
    let approved = proposed.changed(BibleChange::Review {
        index: 0,
        state: Standing::Approved,
    })?;
    let approved_bible = Bible::parse(approved.clone())?;

    let unchanged = approved_bible.changed(BibleChange::Link {
        index: 0,
        from: "ava".into(),
        label: "carries".into(),
        to: "relic".into(),
    })?;
    assert_eq!(unchanged, approved);

    let edited = approved_bible.changed(BibleChange::Link {
        index: 0,
        from: " @ava ".into(),
        label: "protects".into(),
        to: " @relic ".into(),
    })?;
    let before = value(&approved);
    let after = value(&edited);
    assert_eq!(after["relationships"][0]["state"], "proposed");
    assert_eq!(after["relationships"][0]["label"], "protects");
    assert_eq!(
        after["relationships"][0]["legacy_link_field"],
        before["relationships"][0]["legacy_link_field"]
    );
    assert_eq!(
        after["relationships"][0]["sources"],
        before["relationships"][0]["sources"]
    );
    assert_eq!(after["relationships"][1], before["relationships"][1]);
    assert_eq!(after["notes"], before["notes"]);
    Ok(())
}

#[test]
fn parse_and_link_edits_reject_unknown_endpoints() -> Result<()> {
    let mut dangling = value(&notebook());
    dangling["relationships"][0]["to"] = json!("missing");
    assert!(
        Bible::parse(dangling.to_string())
            .err()
            .unwrap()
            .to_string()
            .contains("Unknown endpoint")
    );

    let bible = Bible::parse(notebook())?;
    assert!(
        bible
            .changed(BibleChange::Link {
                index: 0,
                from: "ava".into(),
                label: "carries".into(),
                to: "missing".into(),
            })
            .unwrap_err()
            .to_string()
            .contains("existing entry IDs")
    );
    Ok(())
}

#[test]
fn entry_edits_preserve_unknown_fields_evidence_and_name_based_facts() -> Result<()> {
    let before = notebook();
    let after = Bible::parse(before.clone())?.changed(BibleChange::Entry {
        id: "ava".into(),
        name: "  Evelyn  ".into(),
        description: "  A retired courier  ".into(),
    })?;
    let before = value(&before);
    let after = value(&after);

    assert_eq!(after["unknown_top_level"], before["unknown_top_level"]);
    assert_eq!(after["entities"][0]["name"], "Evelyn");
    assert_eq!(after["entities"][0]["description"], "A retired courier");
    assert_eq!(
        after["entities"][0]["sources"],
        before["entities"][0]["sources"]
    );
    assert_eq!(after["entities"][0]["custom_entity_field"], "unchanged");
    assert_eq!(after["notes"], before["notes"]);
    assert_eq!(after["notes"][0]["subject"], "Ava");
    Ok(())
}

#[test]
fn public_story_entries_add_evidence_and_rename_without_rewriting_legacy_facts() -> Result<()> {
    let with_entry = StoryEntry::Entity {
        id: "sol".into(),
        kind: "character".into(),
        name: "Sol".into(),
        description: "A pilot".into(),
        quote: "Sol landed.".into(),
    }
    .append(&notebook(), "scene-3")?;
    let with_link = StoryEntry::Relationship {
        from: "@sol".into(),
        label: "protects".into(),
        to: "@relic".into(),
        quote: "Sol guarded it.".into(),
    }
    .append(&with_entry, "scene-3")?;
    let renamed = StoryEntry::Rename {
        id: "ava".into(),
        name: "Evelyn".into(),
    }
    .append(&with_link, "scene-4")?;
    let data = value(&renamed);

    assert_eq!(
        data["entities"][3]["sources"],
        json!([{"scene": "scene-3", "quote": "Sol landed."}])
    );
    assert_eq!(data["relationships"][2]["from"], "sol");
    assert_eq!(data["relationships"][2]["to"], "relic");
    assert_eq!(data["relationships"][2]["state"], "proposed");
    assert_eq!(
        data["relationships"][2]["sources"],
        json!([{"scene": "scene-3", "quote": "Sol guarded it."}])
    );
    assert_eq!(data["entities"][0]["name"], "Evelyn");
    assert_eq!(data["notes"][0]["subject"], "Ava");
    Ok(())
}

#[test]
fn bible_projection_keeps_fact_quotes() -> Result<()> {
    let bible = Bible::parse(notebook())?;
    assert!(bible.facts[0].1.contains("[source: scene-1]"));
    assert!(bible.facts[0].1.contains("“Harbor-born.”"));
    Ok(())
}
