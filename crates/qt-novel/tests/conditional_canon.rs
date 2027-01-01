use anyhow::Result;
use qt_novel::{
    Book, Choice, Reader, ReaderPage, ReadingRoute, RouteFact, Scene, StoryStructure, Viewpoint,
};
use serde_json::Value;
use std::{fs, path::Path};

fn canon_book(root: &Path) -> Result<()> {
    let mut book = Book::create(root, "Conditional canon")?;
    book.scenes.clear();
    for id in ["start", "left", "right", "merge", "end"] {
        book.scenes.push(Scene {
            id: id.into(),
            title: id.into(),
            ..Default::default()
        });
        fs::write(
            root.join(format!("manuscript/{id}.md")),
            format!("{id} prose"),
        )?;
    }
    book.save(root)?;

    let mut graph = StoryStructure::default();
    graph.set_entry("start");
    for (from, label, to) in [
        ("start", "Left", "left"),
        ("start", "Right", "right"),
        ("left", "Merge", "merge"),
        ("right", "Merge", "merge"),
        ("merge", "Finish", "end"),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph
        .choices
        .get_mut("start")
        .unwrap()
        .iter_mut()
        .find(|choice| choice.label == "Left")
        .unwrap()
        .rules
        .grant
        .insert("saw-lantern".into());
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"schema":1,"entities":[{"id":"mara","name":"Mara","kind":"character"}],"relationships":[],"notes":[{"kind":"fact","claim":"the tide is high","state":"approved","sources":[{"scene":"start"}],"reader_at":["start"]}]}"#,
    )?;
    Ok(())
}

fn options(reader: &Reader, route: &ReadingRoute) -> Vec<Choice> {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("expected a scene");
    };
    choices
}

fn route(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().expect("fixture has an entry");
    for label in labels {
        let choice = options(reader, &route)
            .into_iter()
            .find(|choice| choice.label == *label)
            .unwrap_or_else(|| panic!("missing choice {label}"));
        route.follow(&choice);
    }
    route
}

fn guarded_fact(reader: &Reader, root: &Path, route: &ReadingRoute, fact: RouteFact) -> Result<()> {
    let preview = reader.preview_fact(root, route, fact)?;
    reader.approve_fact(root, &preview)
}

#[test]
fn conditional_canon_is_scoped_to_actual_arrivals_and_preserves_legacy_facts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let reader = Reader::load(root)?;
    let left = route(&reader, &["Left", "Merge"]);
    let right = route(&reader, &["Right", "Merge"]);

    guarded_fact(
        &reader,
        root,
        &left,
        RouteFact {
            flag: "saw-lantern".into(),
            absent: false,
            subject: "Lantern".into(),
            claim: "the lantern is blue".into(),
            reader: true,
            known_by: String::new(),
        },
    )?;

    let left_reader = left.viewpoint(root, &Viewpoint::Reader)?;
    let right_reader = right.viewpoint(root, &Viewpoint::Reader)?;
    assert!(left_reader.contains("the lantern is blue"));
    assert!(!right_reader.contains("the lantern is blue"));
    // Existing unconditional notebook records do not acquire a route condition.
    assert!(left_reader.contains("the tide is high"));
    assert!(right_reader.contains("the tide is high"));

    let notes: Value = serde_json::from_slice(&fs::read(root.join("story/notes.json"))?)?;
    let note = notes["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["claim"] == "the lantern is blue")
        .unwrap();
    assert_eq!(note["sources"][0]["scene"], "merge");
    assert_eq!(note["reader_at"], serde_json::json!(["merge"]));
    assert_eq!(note["route_condition"]["flag"], "saw-lantern");
    assert_eq!(note["route_condition"]["absent"], false);
    assert!(
        note["route_condition"]["revision"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );

    // The selected report, its isolated prompt, and comparison stay on their
    // respective routes; the unselected arrival is never model evidence.
    let prompt = left.continuity_review_prompt(root, &Viewpoint::Reader, &left_reader)?;
    assert!(prompt.contains("the lantern is blue"));
    assert!(
        !right
            .continuity_review_prompt(root, &Viewpoint::Reader, &right_reader)?
            .contains("the lantern is blue")
    );
    assert!(
        left.compare(root, &Viewpoint::Reader)?
            .contains("Sometimes · Truth · Lantern")
    );

    right.save(root, "right-arrival")?;
    let comparison = reader.convergence(root, &left, "right-arrival", &Viewpoint::Reader)?;
    assert!(
        comparison
            .current_only
            .iter()
            .any(|finding| format!("{finding:?}").contains("the lantern is blue"))
    );
    assert!(
        !comparison
            .saved_only
            .iter()
            .any(|finding| format!("{finding:?}").contains("the lantern is blue"))
    );
    Ok(())
}

#[test]
fn conditional_canon_tracks_disclosure_staleness_and_character_scope() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let reader = Reader::load(root)?;
    let left = route(&reader, &["Left", "Merge"]);

    guarded_fact(
        &reader,
        root,
        &left,
        RouteFact {
            flag: "saw-lantern".into(),
            absent: false,
            subject: "Mara".into(),
            claim: "Mara saw the blue lantern".into(),
            reader: false,
            known_by: "@mara".into(),
        },
    )?;
    assert!(
        !left
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("Mara saw the blue lantern")
    );
    assert!(
        left.viewpoint(root, &Viewpoint::Character("@mara".into()))?
            .contains("Mara saw the blue lantern")
    );

    // Approval binds the rendered current scene, not merely its ID. Editing
    // the scene after preview makes that specific approval unusable.
    let stale = reader.preview_fact(
        root,
        &left,
        RouteFact {
            flag: "saw-lantern".into(),
            absent: false,
            subject: "Lantern".into(),
            claim: "the glass is cracked".into(),
            reader: true,
            known_by: String::new(),
        },
    )?;
    fs::write(root.join("manuscript/merge.md"), "changed after preview")?;
    assert!(reader.approve_fact(root, &stale).is_err());
    assert!(
        !left
            .viewpoint(root, &Viewpoint::Character("@mara".into()))?
            .contains("Mara saw the blue lantern")
    );
    fs::write(root.join("manuscript/merge.md"), "merge prose")?;

    // A loop removes and then reacquires the same flag. The old conditional
    // disclosure remains evidence of the earlier arrival; the new arrival is
    // evaluated from replayed state rather than leaking an unvisited route.
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph.add_choice("merge", "Loop", "start")?;
    graph
        .choices
        .get_mut("merge")
        .unwrap()
        .iter_mut()
        .find(|choice| choice.label == "Loop")
        .unwrap()
        .rules
        .remove
        .insert("saw-lantern".into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let after_removal = route(&reader, &["Left", "Merge", "Loop"]);
    let absent = reader.preview_fact(
        root,
        &after_removal,
        RouteFact {
            flag: "saw-lantern".into(),
            absent: true,
            subject: "Lantern".into(),
            claim: "the lantern is no longer in view".into(),
            reader: true,
            known_by: String::new(),
        },
    )?;
    reader.approve_fact(root, &absent)?;
    assert!(
        after_removal
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("no longer in view")
    );
    let previous = after_removal.viewpoint(root, &Viewpoint::Character("@mara".into()))?;
    assert!(
        previous.contains("Earlier disclosure") && previous.contains("Mara saw the blue lantern")
    );
    assert!(!previous.contains("Truth · Mara"));
    let looped = route(&reader, &["Left", "Merge", "Loop", "Left", "Merge"]);
    assert!(
        looped
            .viewpoint(root, &Viewpoint::Character("@mara".into()))?
            .contains("Mara saw the blue lantern")
    );
    let past = looped.viewpoint(root, &Viewpoint::Reader)?;
    assert!(past.contains("Earlier disclosure") && past.contains("no longer in view"));
    assert!(!past.contains("Truth · Lantern"));
    assert!(
        !looped
            .viewpoint(root, &Viewpoint::Character("@mara".into()))?
            .contains("Earlier disclosure")
    );
    let opposite = route(&reader, &["Right", "Merge"]);
    assert!(
        !opposite
            .viewpoint(root, &Viewpoint::Character("@mara".into()))?
            .contains("Mara saw the blue lantern")
    );
    Ok(())
}

#[test]
fn conditional_evidence_tracks_the_rendered_passage_and_each_reveal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph
        .discoveries
        .insert("start".into(), ["awake".into()].into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let left = route(&reader, &["Left", "Merge"]);
    let right = route(&reader, &["Right", "Merge"]);
    right.save(root, "right")?;
    let alternate = reader.preview_variant(
        root,
        &left,
        "right",
        qt_novel::ProseVariant {
            flag: "saw-lantern".into(),
            markdown: "The lantern is alight.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &alternate)?;
    // Both paths have the required flag. Only one actually saw the cited passage.
    guarded_fact(
        &reader,
        root,
        &left,
        RouteFact {
            flag: "awake".into(),
            absent: false,
            subject: "Lantern".into(),
            claim: "glows amber".into(),
            reader: false,
            known_by: "@mara".into(),
        },
    )?;
    let path = root.join("story/notes.json");
    let original = fs::read_to_string(&path)?;
    let notes: Value = serde_json::from_str(&original)?;
    let record = notes["notes"].as_array().unwrap().last().unwrap();
    let reveal = qt_novel::StoryEntry::Reveal {
        id: record["id"].as_str().unwrap().into(),
        expected: record.clone(),
        known_by: String::new(),
        reader: true,
    };
    fs::write(&path, reveal.append(&original, "end")?)?;
    let mara = Viewpoint::Character("@mara".into());
    assert!(left.viewpoint(root, &mara)?.contains("glows amber"));
    assert!(!right.viewpoint(root, &mara)?.contains("glows amber"));
    assert!(
        !left
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("glows amber")
    );
    let finish = route(&reader, &["Left", "Merge", "Finish"]);
    let other = route(&reader, &["Right", "Merge", "Finish"]);
    let shown = finish.viewpoint(root, &Viewpoint::Reader)?;
    assert!(shown.contains("glows amber") && shown.contains("learned in end [evidence: merge]"));
    assert!(
        !other
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("glows amber")
    );
    assert!(
        finish
            .compare(root, &Viewpoint::Reader)?
            .contains("Sometimes · Truth · Lantern")
    );
    let book = Book::load(root)?;
    for view in ["bible", "character", "profile", "continuity", "search"] {
        let query = if matches!(view, "character" | "profile") {
            "@mara"
        } else {
            "amber"
        };
        assert!(!qt_novel::report(root, &book, view, query, None)?.contains("glows amber"));
    }
    let bible = qt_novel::Bible::parse(fs::read_to_string(&path)?)?;
    assert!(bible.knowledge(&book, "mara", "end")?.is_empty());
    reader.remove_variant(root, &left)?;
    assert!(
        finish
            .continuity_review_prompt(root, &Viewpoint::Reader, &shown)
            .is_err()
    );
    assert!(
        !finish
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("glows amber")
    );
    Ok(())
}

#[test]
fn narrative_hover_replays_the_selected_arrival_and_rejects_replaced_routes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let reader = Reader::load(root)?;
    let left = route(&reader, &["Left", "Merge"]);
    let right = route(&reader, &["Right", "Merge"]);
    left.save(root, "Lamp")?;
    right.save(root, "Dark")?;
    let bible=qt_novel::Bible::parse(serde_json::json!({
        "entities":[{"id":"mara","name":"Mara","kind":"character"}],
        "notes":[
            {"subject_id":"mara","claim":"Left path","state":"approved","reader_at":["left"],"sources":[{"scene":"left"}]},
            {"subject_id":"mara","claim":"Too soon","state":"approved","reader_at":["merge"],"sources":[{"scene":"merge"}]}
        ]
    }).to_string())?;
    let book = Book::load(root)?;
    let hover = |name| bible.route_disclosures(root, &book, "merge", name, &Viewpoint::Reader);
    let lamp = hover("Lamp")?;
    lamp.verify(root)?;
    assert_eq!(lamp.facts["mara"].len(), 1);
    assert!(lamp.facts["mara"][0].contains("Left path"));
    assert!(hover("Dark")?.facts.is_empty());
    assert!(
        bible
            .route_disclosures(root, &book, "left", "Lamp", &Viewpoint::Reader)
            .is_err()
    );
    // Saves refuse duplicate names. Simulate an external checkpoint replacement.
    let path = root.join(".qt/reading-routes.json");
    let mut checkpoints: Value = serde_json::from_slice(&fs::read(&path)?)?;
    checkpoints["routes"]["Lamp"] = checkpoints["routes"]["Dark"].clone();
    fs::write(path, serde_json::to_vec(&checkpoints)?)?;
    assert!(lamp.verify(root).is_err());
    let dark = hover("Dark")?;
    fs::write(root.join("manuscript/right.md"), "changed")?;
    assert!(dark.verify(root).is_err());
    Ok(())
}

#[test]
fn delayed_disclosure_follows_each_audience_on_the_selected_route() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let reader = Reader::load(root)?;
    let source = route(&reader, &["Left"]);
    let fact = |claim: &str| RouteFact {
        flag: "saw-lantern".into(),
        subject: "Lantern".into(),
        claim: claim.into(),
        reader: true,
        known_by: "@mara".into(),
        ..Default::default()
    };

    for (claim, reader_scene, character_scene) in [
        ("the wick is silver", "merge", "end"),
        ("the handle is silver", "end", "merge"),
    ] {
        let preview = reader.preview_fact_with_reveals(
            root,
            &source,
            fact(claim),
            qt_novel::FactReveals {
                reader: Some(reader_scene.into()),
                characters: Some(character_scene.into()),
            },
        )?;
        assert!(
            preview.summary().contains(reader_scene),
            "{}",
            preview.summary()
        );
        assert!(
            preview.summary().contains(character_scene),
            "{}",
            preview.summary()
        );
        reader.approve_fact(root, &preview)?;
    }
    // The ordinary approval path remains immediate.
    guarded_fact(&reader, root, &source, fact("the flame is blue"))?;
    let mara = Viewpoint::Character("@mara".into());
    let reader_view = Viewpoint::Reader;
    let at_source = source.viewpoint(root, &reader_view)?;
    assert!(at_source.contains("the flame is blue"));
    assert!(!at_source.contains("the wick is silver"));
    assert!(!at_source.contains("the handle is silver"));
    assert!(
        !source
            .viewpoint(root, &mara)?
            .contains("the wick is silver")
    );
    assert!(
        !source
            .viewpoint(root, &mara)?
            .contains("the handle is silver")
    );

    let mut arrival = route(&reader, &["Left", "Merge"]);
    let r = arrival.viewpoint(root, &reader_view)?;
    let c = arrival.viewpoint(root, &mara)?;
    assert!(r.contains("the wick is silver") && !r.contains("the handle is silver"));
    assert!(c.contains("the handle is silver") && !c.contains("the wick is silver"));
    let finish = options(&reader, &arrival)
        .into_iter()
        .find(|c| c.label == "Finish")
        .unwrap();
    arrival.follow(&finish);
    for view in [&reader_view, &mara] {
        let text = arrival.viewpoint(root, view)?;
        assert!(text.contains("the wick is silver") && text.contains("the handle is silver"));
    }
    arrival.back();
    assert!(
        !arrival
            .viewpoint(root, &reader_view)?
            .contains("the handle is silver")
    );
    assert!(
        !arrival
            .viewpoint(root, &mara)?
            .contains("the wick is silver")
    );
    arrival.follow(&finish);
    assert!(
        arrival
            .viewpoint(root, &reader_view)?
            .contains("the handle is silver")
    );
    assert!(
        arrival
            .viewpoint(root, &mara)?
            .contains("the wick is silver")
    );

    let opposite = route(&reader, &["Right", "Merge", "Finish"]);
    for view in [&reader_view, &mara] {
        let text = opposite.viewpoint(root, view)?;
        assert!(!text.contains("the wick is silver") && !text.contains("the handle is silver"));
    }
    Ok(())
}

#[test]
fn delayed_disclosure_rejects_missing_destinations_and_stale_evidence() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let reader = Reader::load(root)?;
    let source = route(&reader, &["Left"]);
    let fact = RouteFact {
        flag: "saw-lantern".into(),
        subject: "Lantern".into(),
        claim: "the glass is green".into(),
        reader: true,
        known_by: "@mara".into(),
        ..Default::default()
    };
    for reveals in [
        qt_novel::FactReveals {
            reader: Some("missing".into()),
            characters: None,
        },
        qt_novel::FactReveals {
            reader: None,
            characters: Some("missing".into()),
        },
    ] {
        assert!(
            reader
                .preview_fact_with_reveals(root, &source, fact.clone(), reveals)
                .is_err()
        );
    }
    let reveals = qt_novel::FactReveals {
        reader: Some("merge".into()),
        characters: Some("end".into()),
    };
    let preview = reader.preview_fact_with_reveals(root, &source, fact.clone(), reveals.clone())?;
    let notebook = root.join("story/notes.json");
    let original = fs::read(&notebook)?;
    fs::write(&notebook, [original.as_slice(), b"\n"].concat())?;
    let changed = fs::read(&notebook)?;
    assert!(reader.approve_fact(root, &preview).is_err());
    assert_eq!(fs::read(&notebook)?, changed);
    fs::write(&notebook, &original)?;

    let preview = reader.preview_fact_with_reveals(root, &source, fact, reveals)?;
    fs::write(root.join("manuscript/end.md"), "changed destination")?;
    assert!(reader.approve_fact(root, &preview).is_err());
    assert_eq!(fs::read(&notebook)?, original);
    Ok(())
}

#[test]
fn conditional_reveal_before_source_requires_a_later_revisit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph.add_choice("merge", "Return", "left")?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let first_merge = route(&reader, &["Left", "Merge"]);
    guarded_fact(
        &reader,
        root,
        &first_merge,
        RouteFact {
            flag: "saw-lantern".into(),
            absent: false,
            subject: "Lantern".into(),
            claim: "the signal is violet".into(),
            reader: true,
            known_by: String::new(),
        },
    )?;
    let path = root.join("story/notes.json");
    let mut notes: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let note = notes["notes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|note| note["claim"] == "the signal is violet")
        .unwrap();
    note["reader_at"] = serde_json::json!(["left"]);
    fs::write(&path, serde_json::to_vec_pretty(&notes)?)?;
    assert!(
        !first_merge
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("the signal is violet")
    );
    let revisited = route(&reader, &["Left", "Merge", "Return"]);
    assert!(
        revisited
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("the signal is violet")
    );
    assert!(
        first_merge
            .compare(root, &Viewpoint::Reader)?
            .contains("Sometimes · Truth · Lantern")
    );
    Ok(())
}

#[test]
fn compound_discoveries_require_all_states_and_fail_closed() -> Result<()> {
    use qt_novel::{DiscoveryRequirement, FactReveals};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    canon_book(root)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph
        .discoveries
        .insert("start".into(), ["awake".into()].into());
    graph
        .choices
        .get_mut("start")
        .unwrap()
        .iter_mut()
        .find(|choice| choice.label == "Right")
        .unwrap()
        .rules
        .grant
        .insert("fog".into());
    graph.choices.get_mut("merge").unwrap()[0]
        .rules
        .remove
        .insert("awake".into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let left = route(&reader, &["Left", "Merge"]);
    let right = route(&reader, &["Right", "Merge"]);
    let fact = RouteFact {
        flag: "saw-lantern".into(),
        subject: "Lantern".into(),
        claim: "the flame is silver".into(),
        reader: true,
        ..Default::default()
    };
    let requirements = vec![
        DiscoveryRequirement {
            flag: "awake".into(),
            absent: false,
        },
        DiscoveryRequirement {
            flag: "fog".into(),
            absent: true,
        },
    ];
    let preview = reader.preview_fact_with_conditions(
        root,
        &left,
        fact.clone(),
        FactReveals::default(),
        requirements.clone(),
    )?;
    assert!(preview.summary().contains("awake present"));
    assert!(preview.summary().contains("fog absent"));
    assert!(
        reader
            .preview_fact_with_conditions(
                root,
                &right,
                fact.clone(),
                FactReveals::default(),
                requirements.clone()
            )
            .is_err()
    );
    for bad in [
        vec![
            DiscoveryRequirement {
                flag: "awake".into(),
                absent: false,
            },
            DiscoveryRequirement {
                flag: "awake".into(),
                absent: true,
            },
        ],
        vec![DiscoveryRequirement {
            flag: "saw-lantern".into(),
            absent: true,
        }],
        vec![DiscoveryRequirement {
            flag: "unknown".into(),
            absent: false,
        }],
        vec![DiscoveryRequirement {
            flag: "bad flag".into(),
            absent: false,
        }],
        vec![
            DiscoveryRequirement {
                flag: "awake".into(),
                absent: false
            };
            4
        ],
    ] {
        assert!(
            reader
                .preview_fact_with_conditions(
                    root,
                    &left,
                    fact.clone(),
                    FactReveals::default(),
                    bad
                )
                .is_err()
        );
    }
    reader.approve_fact(root, &preview)?;
    assert!(
        left.viewpoint(root, &Viewpoint::Reader)?
            .contains("the flame is silver")
    );
    assert!(
        !right
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("the flame is silver")
    );
    // The primary discovery remains present. Losing a secondary
    // requirement alone is enough to end the current disclosure.
    let mut finish = route(&reader, &["Left", "Merge", "Finish"]);
    let earlier = finish.viewpoint(root, &Viewpoint::Reader)?;
    assert!(earlier.contains("Earlier disclosure") && earlier.contains("the flame is silver"));
    assert!(!earlier.contains("Truth · Lantern"));
    finish.back();
    assert_eq!(
        finish.viewpoint(root, &Viewpoint::Reader)?,
        left.viewpoint(root, &Viewpoint::Reader)?
    );
    let comparison = left.compare(root, &Viewpoint::Reader)?;
    assert!(
        comparison.contains("Sometimes · Truth · Lantern"),
        "{comparison}"
    );
    let path = root.join("story/notes.json");
    let original = fs::read(&path)?;
    let mut notes: Value = serde_json::from_slice(&original)?;
    let note = notes["notes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["claim"] == "the flame is silver")
        .unwrap();
    assert_eq!(
        note["route_condition"]["additional"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let valid_additional = note["route_condition"]["additional"].clone();
    for invalid in [
        serde_json::Value::Null,
        serde_json::json!([]),
        serde_json::json!([{"flag":"awake", "absent":false, "unexpected":true}]),
        serde_json::json!([{"flag":"awake", "absent":"invalid"}]),
    ] {
        let note = notes["notes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|n| n["claim"] == "the flame is silver")
            .unwrap();
        note["route_condition"]["additional"] = invalid;
        fs::write(&path, serde_json::to_vec(&notes)?)?;
        assert!(
            !left
                .viewpoint(root, &Viewpoint::Reader)?
                .contains("the flame is silver")
        );
    }
    assert_eq!(valid_additional.as_array().unwrap().len(), 2);
    fs::write(path, original)?;
    Ok(())
}
