use anyhow::Result;
use qt_novel::{
    Book, Choice, DiscoveryRequirement, ProseVariant, Reader, ReaderPage, ReadingRoute, RouteFact,
    StoryStructure, Viewpoint,
    story_context::{Options, Request},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

fn setup(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "Passage facts")?;
    book.add_scene(root, "Bridge")?;
    book.add_scene(root, "Ending")?;
    for (scene, prose) in
        book.scenes
            .iter()
            .zip(["At the gate.", "The bridge is empty.", "At the end."])
    {
        fs::write(root.join(scene.path()), prose)?;
    }
    let (start, bridge, end) = (&book.scenes[0].id, &book.scenes[1].id, &book.scenes[2].id);
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    graph
        .discoveries
        .insert(start.clone(), BTreeSet::from(["awake".into()]));
    graph.add_choice(start, "Key", bridge)?;
    graph.add_choice(start, "No key", bridge)?;
    graph.choices.get_mut(start).unwrap()[0]
        .rules
        .grant
        .insert("key".into());
    graph.add_choice(bridge, "Return", start)?;
    graph.choices.get_mut(bridge).unwrap()[0]
        .rules
        .remove
        .insert("key".into());
    graph.add_choice(bridge, "Finish", end)?;
    graph.toggle_ending(end)?;
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"schema":1,"entities":[{"id":"mara","name":"Mara","kind":"character"}],"relationships":[],"notes":[]}"#,
    )?;
    Ok(book)
}
fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("expected scene")
    };
    let choice: Choice = choices
        .into_iter()
        .find(|c| c.label == label)
        .expect("choice missing");
    route.follow(&choice);
}
fn fact(claim: &str, reader: bool, known_by: &str) -> RouteFact {
    RouteFact {
        flag: "awake".into(),
        subject: "Bridge".into(),
        claim: claim.into(),
        reader,
        known_by: known_by.into(),
        ..Default::default()
    }
}

#[test]
fn passage_facts_clear_on_departure_restore_on_back_and_do_not_follow_other_renderings()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = setup(root)?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    take(&reader, &mut base, "No key");
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    take(&reader, &mut keyed, "Key");
    let variant = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "A lantern illuminates the bridge.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &variant)?;
    let extra = vec![DiscoveryRequirement {
        flag: "key".into(),
        absent: false,
    }];
    let reader_ticket = reader.preview_passage_fact(
        root,
        &keyed,
        fact("LOCAL_READER_MARKER", true, ""),
        extra.clone(),
    )?;
    reader.approve_fact(root, &reader_ticket)?;
    let char_ticket = reader.preview_passage_fact(
        root,
        &keyed,
        fact("LOCAL_MARA_MARKER", false, "@mara"),
        extra,
    )?;
    reader.approve_fact(root, &char_ticket)?;
    let persistent = reader.preview_fact(root, &keyed, fact("PERSISTENT_MARKER", true, ""))?;
    reader.approve_fact(root, &persistent)?;
    let mara = Viewpoint::Character("@mara".into());
    assert!(
        keyed
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_READER_MARKER")
    );
    assert!(
        !keyed
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_MARA_MARKER")
    );
    assert!(keyed.viewpoint(root, &mara)?.contains("LOCAL_MARA_MARKER"));
    assert!(
        !base
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_READER_MARKER")
    );
    let data: Value = serde_json::from_slice(&fs::read(root.join("story/notes.json"))?)?;
    let note = data["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["claim"] == "LOCAL_READER_MARKER")
        .unwrap();
    assert_eq!(note["route_condition"]["scope"], "passage");
    let persistent = data["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["claim"] == "PERSISTENT_MARKER")
        .unwrap();
    assert!(persistent["route_condition"].get("scope").is_none());
    keyed.save(root, "keyed")?;
    let (reloaded, mut restored) = Reader::resume(root, "keyed")?;
    assert!(
        restored
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_READER_MARKER")
    );
    take(&reloaded, &mut restored, "Finish");
    let view = restored.viewpoint(root, &Viewpoint::Reader)?;
    assert!(!view.contains("LOCAL_READER_MARKER") && view.contains("PERSISTENT_MARKER"));
    assert!(
        !restored
            .viewpoint(root, &mara)?
            .contains("LOCAL_MARA_MARKER")
    );
    restored.save(root, "after")?;
    let req = Request {
        options: Options {
            route: Some("after".into()),
            facts: true,
            ..Default::default()
        },
        path: book.scenes[2].path(),
        prose: "At the end.".into(),
        span: None,
        context_window: 32768,
        output_reserve: 1024,
    };
    assert!(!req.preview(root)?.prompt.contains("LOCAL_READER_MARKER"));
    restored.back();
    assert!(
        restored
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_READER_MARKER")
    );
    take(&reloaded, &mut restored, "Return");
    take(&reloaded, &mut restored, "No key");
    assert!(
        !restored
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_READER_MARKER")
    );
    assert!(
        !restored
            .viewpoint(root, &mara)?
            .contains("LOCAL_MARA_MARKER")
    );
    let out = tempfile::tempdir()?;
    qt_novel::export_interactive_html(root, "passage", &out.path().join("story.html"))?;
    let html = fs::read_to_string(out.path().join("story.html"))?;
    assert!(!html.contains("LOCAL_READER_MARKER") && !html.contains("LOCAL_MARA_MARKER"));
    Ok(())
}

#[test]
fn passage_ticket_refuses_stale_and_scope_malformed_or_delayed_records() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = setup(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    take(&reader, &mut route, "No key");
    let stale = reader.preview_passage_fact(root, &route, fact("STALE_LOCAL", true, ""), vec![])?;
    let source = root.join(book.scenes[1].path());
    fs::write(&source, "Changed evidence")?;
    assert!(reader.approve_fact(root, &stale).is_err());
    fs::write(&source, "The bridge is empty.")?;
    let ticket =
        reader.preview_passage_fact(root, &route, fact("LOCAL_VALID", true, ""), vec![])?;
    reader.approve_fact(root, &ticket)?;
    let path = root.join("story/notes.json");
    let original = fs::read(&path)?;
    let mut data: Value = serde_json::from_slice(&original)?;
    for invalid in [Value::Null, json!("future"), json!(true)] {
        let note = data["notes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|n| n["claim"] == "LOCAL_VALID")
            .unwrap();
        note["route_condition"]["scope"] = invalid;
        fs::write(&path, serde_json::to_vec(&data)?)?;
        assert!(
            !route
                .viewpoint(root, &Viewpoint::Reader)?
                .contains("LOCAL_VALID")
        );
    }
    let note = data["notes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["claim"] == "LOCAL_VALID")
        .unwrap();
    note["route_condition"]["scope"] = json!("passage");
    note["reader_at"] = json!([book.scenes[2].id]);
    fs::write(&path, serde_json::to_vec(&data)?)?;
    assert!(
        !route
            .viewpoint(root, &Viewpoint::Reader)?
            .contains("LOCAL_VALID")
    );
    fs::write(path, original)?;
    Ok(())
}

#[test]
fn arrival_approvals_pin_the_rendered_variant_and_reject_overlapping_quotes() -> Result<()> {
    use qt_novel::story_ledger::{ArrivalReview, Status};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    setup(root)?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    take(&reader, &mut base, "No key");
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    take(&reader, &mut keyed, "Key");
    let variant = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "A silver lamp. ééé".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &variant)?;
    let review = ArrivalReview::load(root, &reader, &keyed)?;
    assert!(review.stage(root, "Lamp", "Silver", "éé").is_err());
    assert!(
        review
            .stage(root, "Lamp", "Silver", "bridge is empty")
            .is_err()
    );
    let staged = review.stage(root, "Lamp", "Silver", "silver lamp")?;
    let id = staged.items()[0].id;
    assert!(staged.decide(root, id, Status::Approved)?.items()[0].current);
    assert!(
        ArrivalReview::load(root, &reader, &base)?
            .items()
            .is_empty()
    );
    let changed = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "A silver lamp. The wind rose.".into(),
        },
    )?;
    let changed = reader.approve_variant(root, &changed)?;
    let review = ArrivalReview::load(root, &changed, &keyed)?;
    assert!(review.items()[0].stale && !review.items()[0].current);
    Ok(())
}
