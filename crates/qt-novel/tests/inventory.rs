use anyhow::Result;
use qt_novel::{
    Book, Choice, ChoiceRules, PlayPolicy, ProseVariant, Reader, ReaderPage, ReadingRoute,
    StoryStructure,
};
use std::{collections::BTreeSet, fs, path::Path};

fn setup(root: &Path) -> Result<(Book, StoryStructure)> {
    let mut book = Book::create(root, "Inventory")?;
    for title in ["Key", "Store", "Vault"] {
        book.add_scene(root, title)?;
    }
    let [start, key, store, vault] = book
        .scenes
        .iter()
        .map(|s| s.id.clone())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Take", &key)?;
    graph.add_choice(&start, "Leave", &store)?;
    graph.add_choice(&key, "Drop", &store)?;
    graph.add_choice(&key, "Keep", &store)?;
    graph.choices.get_mut(&key).unwrap()[0]
        .rules
        .remove
        .insert("key".into());
    graph.add_choice(&store, "Recover", &key)?;
    graph.add_choice(&store, "Unlock", &vault)?;
    graph.choices.get_mut(&store).unwrap()[1]
        .requires
        .insert("key".into());
    graph
        .discoveries
        .insert(key, BTreeSet::from(["key".into()]));
    graph
        .discoveries
        .insert(vault, BTreeSet::from(["map".into()]));
    graph
        .inventory_items
        .insert("key".into(), "Brass key".into());
    graph.inventory_items.insert("map".into(), "Sea map".into());
    graph.save(root)?;
    Ok((book, graph))
}

fn choice(reader: &Reader, scene: &str, label: &str) -> Choice {
    let ReaderPage::Scene { choices, .. } = reader.page(scene) else {
        panic!("missing scene")
    };
    choices
        .into_iter()
        .find(|c| c.label == label)
        .expect("offered choice")
}

fn follow(route: &mut ReadingRoute, reader: &Reader, label: &str) {
    route.follow(&choice(reader, route.current(), label));
}

#[test]
fn inventory_tracks_actual_arrivals_guards_back_and_resume() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, mut graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    assert!(route.inventory(&reader)?.is_empty());
    follow(&mut route, &reader, "Take");
    assert_eq!(
        route.inventory(&reader)?.get("key").map(String::as_str),
        Some("Brass key")
    );
    follow(&mut route, &reader, "Drop");
    assert!(route.inventory(&reader)?.is_empty());
    let ReaderPage::Scene { choices, .. } = reader.page(route.current()) else {
        panic!()
    };
    // page() is the scene-level view; route replay applies the actual guard.
    assert!(choices.iter().any(|c| c.label == "Unlock"));
    follow(&mut route, &reader, "Recover");
    assert!(route.inventory(&reader)?.contains_key("key"));
    route.save(root, "recovered")?;
    let (fresh, mut resumed) = Reader::resume(root, "recovered")?;
    assert_eq!(resumed.inventory(&fresh)?, route.inventory(&reader)?);
    resumed.back();
    assert!(resumed.inventory(&fresh)?.is_empty());
    resumed.back();
    assert!(resumed.inventory(&fresh)?.contains_key("key"));

    let mut other = reader.route().unwrap();
    follow(&mut other, &reader, "Leave");
    assert!(other.inventory(&reader)?.is_empty());
    let available = other.history(&reader)?.last().unwrap().offered.clone();
    assert!(!available.iter().any(|c| c.label == "Unlock"));
    follow(&mut other, &reader, "Recover");
    follow(&mut other, &reader, "Keep");
    follow(&mut other, &reader, "Unlock");
    assert_eq!(other.inventory(&reader)?.len(), 2);

    let play = reader.playtest(root, PlayPolicy::First, 12)?;
    assert_eq!(play.visits[1].items_gained, ["Brass key"]);
    assert_eq!(play.visits[2].items_lost, ["Brass key"]);
    assert_eq!(play.visits[3].items_gained, ["Brass key"]);

    // An unrelated item rename does not invalidate the traversed path.
    graph.inventory_items.insert("map".into(), "Chart".into());
    graph.save(root)?;
    assert!(route.inventory(&Reader::load(root)?)?.contains_key("key"));
    graph
        .inventory_items
        .insert("key".into(), "Iron key".into());
    graph.save(root)?;
    assert!(route.inventory(&Reader::load(root)?).is_err());
    assert!(Reader::resume(root, "recovered").is_err());
    assert!(root.join(book.scenes[0].path()).exists());
    Ok(())
}

#[test]
fn private_contract_diagnostics_name_items_and_keep_plain_flags() -> Result<()> {
    use qt_novel::{PassageContract, ReviewMode};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, mut graph) = setup(root)?;
    graph.discoveries.insert(
        book.scenes[0].id.clone(),
        BTreeSet::from(["ordinary".into()]),
    );
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut key = reader.route().unwrap();
    follow(&mut key, &reader, "Take");
    let before = reader
        .prepare_review(root, &key, ReviewMode::Branch)?
        .prompt()
        .to_owned();
    let pin = reader.passage_contract(root, &key)?.pin();
    reader.save_passage_contract(
        root,
        &key,
        &pin,
        Some(PassageContract {
            forbids: BTreeSet::from(["key".into(), "ordinary".into()]),
            ..Default::default()
        }),
    )?;
    let mut store = reader.route().unwrap();
    follow(&mut store, &reader, "Leave");
    let pin = reader.passage_contract(root, &store)?.pin();
    reader.save_passage_contract(
        root,
        &store,
        &pin,
        Some(PassageContract {
            requires: BTreeSet::from(["key".into()]),
            ..Default::default()
        }),
    )?;
    let first = reader.passage_contract(root, &key)?;
    assert_eq!(first.checks[0].forbidden, ["key", "ordinary"]);
    assert!(
        first.checks[0]
            .evidence
            .contains(&"Brass key (key) · discovered at visit 2".into())
    );
    assert!(
        first.checks[0]
            .evidence
            .contains(&"ordinary · discovered at visit 1".into())
    );
    let never = reader.passage_contract(root, &store)?;
    assert_eq!(never.checks[0].missing, ["key"]);
    assert!(
        never.checks[0]
            .evidence
            .contains(&"Brass key (key) · never gained on this path through visit 2".into())
    );
    follow(&mut key, &reader, "Drop");
    let lost = reader.passage_contract(root, &key)?;
    assert!(
        lost.checks[0]
            .evidence
            .contains(&"Brass key (key) · discovered at visit 2, lost at visit 3".into())
    );
    follow(&mut key, &reader, "Recover");
    let reacquired = reader.passage_contract(root, &key)?;
    assert!(
        reacquired.checks[1].evidence.contains(
            &"Brass key (key) · reacquired at visit 4, previously lost at visit 3".into()
        )
    );
    let play = reader.playtest(root, PlayPolicy::First, 8)?;
    assert_eq!(
        play.visits[1].contract.as_ref().unwrap().evidence,
        first.checks[0].evidence
    );
    assert_eq!(
        play.visits[2].contract.as_ref().unwrap().evidence,
        lost.checks[0].evidence
    );
    assert_eq!(
        play.visits[3].contract.as_ref().unwrap().evidence,
        reacquired.checks[1].evidence
    );
    let mut initial = reader.route().unwrap();
    follow(&mut initial, &reader, "Take");
    assert_eq!(
        before,
        reader
            .prepare_review(root, &initial, ReviewMode::Branch)?
            .prompt()
    );
    Ok(())
}

#[test]
fn inventory_validation_rejects_bad_names_ids_and_limits() -> Result<()> {
    let declared = BTreeSet::from(["key".to_owned(), "map".to_owned()]);
    let mut items = std::collections::BTreeMap::from([("key".into(), "Clé".into())]);
    StoryStructure::validate_inventory(&items, &declared)?;
    for invalid in ["", " padded", "line\nbreak", &"é".repeat(81)] {
        items.insert("key".into(), invalid.into());
        assert!(StoryStructure::validate_inventory(&items, &declared).is_err());
    }
    items.insert("key".into(), "Clé".into());
    items.insert("map".into(), "CLÉ".into());
    assert!(StoryStructure::validate_inventory(&items, &declared).is_err());
    items.remove("map");
    items.insert("missing".into(), "Missing".into());
    assert!(StoryStructure::validate_inventory(&items, &declared).is_err());
    let ids = (0..129).map(|n| format!("id{n}")).collect::<BTreeSet<_>>();
    let many = ids.iter().map(|id| (id.clone(), id.clone())).collect();
    assert!(StoryStructure::validate_inventory(&many, &ids).is_err());
    Ok(())
}

#[test]
fn old_extension_field_stays_private_and_legacy_hashes_are_unchanged() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, graph) = setup(root)?;
    let mut value = serde_json::to_value(graph)?;
    let object = value.as_object_mut().unwrap();
    object.remove("qt_public_inventory_v1");
    object.insert(
        "inventory_items".into(),
        serde_json::json!({"private": "author only"}),
    );
    let old: StoryStructure = serde_json::from_value(value)?;
    assert!(old.inventory_items.is_empty());
    assert_eq!(old.extra["inventory_items"]["private"], "author only");
    old.save(root)?;
    let saved = StoryStructure::load(root)?.unwrap();
    assert_eq!(saved.extra["inventory_items"]["private"], "author only");
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    follow(&mut route, &reader, "Take");
    assert!(route.inventory(&reader)?.is_empty());
    route.save(root, "legacy")?;
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(".qt/reading-routes.json"))?)?;
    let pins = &data["routes"]["legacy"]["rule_revisions"];
    let start = &book.scenes[0].id;
    let key = &book.scenes[1].id;
    let arrival =
        qt_novel::writer_profile::digest(&serde_json::to_string(&saved.discoveries[key])?);
    let entry = qt_novel::writer_profile::digest(&serde_json::to_string(&(
        "entry-v1",
        Some(start),
        None::<String>,
    ))?);
    let choice = qt_novel::writer_profile::digest(&serde_json::to_string(&(
        "choice-v1",
        start,
        "Take",
        key,
        BTreeSet::<String>::new(),
        ChoiceRules::default(),
        Some(arrival),
    ))?);
    assert_eq!(pins, &serde_json::json!([entry, choice]));
    Ok(())
}

#[test]
fn public_item_names_do_not_invalidate_approved_prose_variants() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, _) = setup(root)?;
    fs::write(root.join(book.scenes[2].path()), "The store is quiet.")?;
    let reader = Reader::load(root)?;
    let mut ordinary = reader.route().unwrap();
    follow(&mut ordinary, &reader, "Leave");
    ordinary.save(root, "ordinary")?;
    let mut keyed = reader.route().unwrap();
    follow(&mut keyed, &reader, "Take");
    follow(&mut keyed, &reader, "Keep");
    let ticket = reader.preview_variant(
        root,
        &keyed,
        "ordinary",
        ProseVariant {
            flag: "key".into(),
            markdown: "The store glitters.".into(),
        },
    )?;
    reader.approve_variant(root, &ticket)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph
        .inventory_items
        .insert("key".into(), "Iron key".into());
    graph.save(root)?;
    let fresh = Reader::load(root)?;
    let mut keyed = fresh.route().unwrap();
    follow(&mut keyed, &fresh, "Take");
    follow(&mut keyed, &fresh, "Keep");
    assert_eq!(keyed.rendered(&fresh)?.last(), Some(&"The store glitters."));
    Ok(())
}

#[test]
fn convergence_distinguishes_held_items_from_discoveries() -> Result<()> {
    use qt_novel::{RouteFinding, Viewpoint};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    setup(root)?;
    let reader = Reader::load(root)?;
    let mut without = reader.route().unwrap();
    follow(&mut without, &reader, "Leave");
    without.save(root, "without")?;
    let mut with = reader.route().unwrap();
    follow(&mut with, &reader, "Take");
    follow(&mut with, &reader, "Keep");
    let comparison = reader.convergence(root, &with, "without", &Viewpoint::Reader)?;
    assert!(comparison.current_only.contains(&RouteFinding::Item {
        id: "key".into(),
        name: "Brass key".into(),
    }));
    assert!(
        !comparison
            .current_only
            .contains(&RouteFinding::Discovery("key".into()))
    );
    assert!(
        !comparison
            .common
            .iter()
            .chain(&comparison.saved_only)
            .any(|f| matches!(f, RouteFinding::Item { .. }))
    );
    Ok(())
}
