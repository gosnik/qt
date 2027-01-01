use std::{collections::BTreeSet, fs, path::Path};

use anyhow::Result;

use super::*;

fn create_book(root: &Path, scenes: usize) -> Result<crate::Book> {
    let mut book = crate::Book::create(root, "Routes")?;
    for number in 1..scenes {
        book.add_scene(root, &format!("Scene {number}"))?;
    }
    for scene in &book.scenes {
        fs::write(root.join(scene.path()), format!("# {}", scene.title))?;
    }
    Ok(book)
}

fn page_choices(reader: &Reader, id: &str) -> Vec<crate::Choice> {
    let ReaderPage::Scene { choices, .. } = reader.page(id) else {
        panic!("expected scene {id}");
    };
    choices
}

#[test]
fn saved_branching_route_restores_loop_and_rejoining_choice_history() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = create_book(root, 2)?;
    let first = &book.scenes[0].id;
    let second = &book.scenes[1].id;
    let mut graph = crate::StoryStructure::default();
    graph.set_entry(first);
    graph.add_choice(first, "Loop", first)?;
    graph.add_choice(first, "Left", second)?;
    graph.add_choice(first, "Right", second)?;
    graph.add_choice(second, "Again", first)?;
    graph.save(root)?;

    let reader = Reader::load(root)?;
    let mut route = reader.route().expect("graph has an entry");
    for (from, label) in [
        (first.as_str(), "Loop"),
        (first.as_str(), "Left"),
        (second.as_str(), "Again"),
        (first.as_str(), "Right"),
    ] {
        let choice = page_choices(&reader, from)
            .into_iter()
            .find(|choice| choice.label == label)
            .expect("choice exists");
        route.follow(&choice);
    }
    route.back();
    assert_eq!(route.current(), first);
    route.follow(
        &page_choices(&reader, first)
            .into_iter()
            .find(|choice| choice.label == "Right")
            .expect("choice exists"),
    );
    route.save(root, "loop")?;

    assert_eq!(ReadingRoute::names(root)?, ["loop"]);
    // Move choices and change prose without changing any traversed decisions.
    graph.choices.get_mut(first).unwrap().reverse();
    graph.add_choice(second, "Stay", second)?;
    graph.save(root)?;
    fs::write(root.join(book.scenes[1].path()), "Revised prose")?;
    let (fresh, mut resumed) = Reader::resume(root, "loop")?;
    assert_eq!(resumed, route);
    assert!(
        matches!(fresh.page(resumed.current()), ReaderPage::Scene {markdown,..} if markdown == "Revised prose")
    );
    assert_eq!(resumed.len_steps(), 4);
    assert_eq!(resumed.current(), second);
    for expected in [first, second, first, first] {
        resumed.back();
        assert_eq!(resumed.current(), expected);
    }
    assert!(resumed.save(root, " loop ").is_err());
    assert_eq!(Reader::resume(root, "loop")?.1, route);
    assert_eq!(ReadingRoute::names(root)?, ["loop"]);
    Ok(())
}

#[test]
fn stale_choice_is_rejected_on_save_and_resume_without_losing_saved_route() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = create_book(root, 2)?;
    let first = &book.scenes[0].id;
    let second = &book.scenes[1].id;
    let mut graph = crate::StoryStructure::default();
    graph.set_entry(first);
    graph.add_choice(first, "Old choice", second)?;
    graph.save(root)?;

    let preview = Reader::load(root)?;
    let mut route = preview.route().expect("graph has an entry");
    route.follow(&page_choices(&preview, first)[0]);
    route.save(root, "saved")?;

    let mut changed = crate::StoryStructure::default();
    changed.set_entry(first);
    changed.add_choice(first, "Renamed choice", second)?;
    changed.save(root)?;

    assert!(
        route
            .save(root, "new name")
            .unwrap_err()
            .to_string()
            .contains("removed or renamed")
    );
    assert_eq!(ReadingRoute::names(root)?, ["saved"]);
    assert!(
        Reader::resume(root, "saved")
            .unwrap_err()
            .to_string()
            .contains("removed or renamed")
    );
    assert_eq!(ReadingRoute::names(root)?, ["saved"]);
    assert_eq!(page_choices(&preview, first)[0].label, "Old choice");
    Ok(())
}

#[test]
fn stale_entry_missing_scene_changed_target_and_linear_order_are_rejected() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mut book = create_book(root, 3)?;
    let first = book.scenes[0].id.clone();
    let second = book.scenes[1].id.clone();
    let third = book.scenes[2].id.clone();

    let mut graph = crate::StoryStructure::default();
    graph.set_entry(&first);
    graph.add_choice(&first, "Next", &second)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().expect("graph has an entry");
    route.follow(&page_choices(&reader, &first)[0]);

    let mut wrong_entry = crate::StoryStructure::default();
    wrong_entry.set_entry(&second);
    wrong_entry.add_choice(&first, "Next", &second)?;
    wrong_entry.save(root)?;
    assert!(
        route
            .save(root, "entry")
            .unwrap_err()
            .to_string()
            .contains("entry is no longer")
    );

    let mut wrong_target = crate::StoryStructure::default();
    wrong_target.set_entry(&first);
    wrong_target.add_choice(&first, "Next", &third)?;
    wrong_target.save(root)?;
    assert!(
        route
            .save(root, "target")
            .unwrap_err()
            .to_string()
            .contains("now leads to")
    );

    let mut missing_scene = crate::StoryStructure::default();
    missing_scene.set_entry(&first);
    missing_scene.add_choice(&first, "Next", &second)?;
    missing_scene.save(root)?;
    book.scenes.retain(|scene| scene.id != second);
    book.save(root)?;
    assert!(
        route
            .save(root, "missing")
            .unwrap_err()
            .to_string()
            .contains("Missing scene")
    );

    let linear_temp = tempfile::tempdir()?;
    let linear_root = linear_temp.path();
    let mut linear_book = create_book(linear_root, 3)?;
    let linear_reader = Reader::load(linear_root)?;
    let mut linear_route = linear_reader
        .route()
        .expect("linear book has a first scene");
    linear_route.follow(&page_choices(&linear_reader, &linear_book.scenes[0].id)[0]);
    linear_book.scenes.swap(1, 2);
    linear_book.save(linear_root)?;
    assert!(
        linear_route
            .save(linear_root, "linear")
            .unwrap_err()
            .to_string()
            .contains("manuscript order")
    );
    Ok(())
}

#[test]
fn malformed_route_storage_returns_errors_without_panicking() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    create_book(root, 1)?;
    fs::create_dir_all(root.join(".qt"))?;

    fs::write(root.join(FILE), b"not json")?;
    assert!(
        ReadingRoute::names(root)
            .unwrap_err()
            .to_string()
            .contains("Invalid reading routes")
    );

    fs::write(root.join(FILE), br#"{"schema":99,"routes":{}}"#)?;
    assert!(
        ReadingRoute::names(root)
            .unwrap_err()
            .to_string()
            .contains("Unsupported reading routes version 99")
    );
    Ok(())
}

#[test]
fn route_pages_hide_locked_choices_and_backtracking_forgets_discarded_discoveries() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = create_book(root, 3)?;
    let [start, clue, end] = std::array::from_fn(|index| book.scenes[index].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Search", &clue)?;
    graph.add_choice(&start, "Open", &end)?;
    graph.add_choice(&clue, "Return", &start)?;
    graph
        .discoveries
        .insert(clue.clone(), BTreeSet::from(["key".into()]));
    graph.choices.get_mut(&start).unwrap()[1]
        .requires
        .insert("key".into());
    graph.save(root)?;

    let reader = Reader::load(root)?;
    let mut route = reader.route().expect("entry exists");
    let ReaderPage::Scene {
        choices, blocked, ..
    } = reader.route_page(&route)
    else {
        panic!("expected start scene");
    };
    assert_eq!(blocked, 1);
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect::<Vec<_>>(),
        ["Search"]
    );

    route.follow(&page_choices(&reader, &start)[0]);
    route.follow(&page_choices(&reader, &clue)[0]);
    let ReaderPage::Scene {
        choices, blocked, ..
    } = reader.route_page(&route)
    else {
        panic!("expected returned start scene");
    };
    assert_eq!(blocked, 0);
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect::<Vec<_>>(),
        ["Search", "Open"]
    );

    route.back();
    route.back();
    assert_eq!(route.visited().collect::<Vec<_>>(), [start.as_str()]);
    let ReaderPage::Scene { blocked, .. } = reader.route_page(&route) else {
        panic!("expected reset start scene");
    };
    assert_eq!(blocked, 1);
    Ok(())
}

#[test]
fn saved_route_is_rejected_when_a_past_choice_loses_its_required_discovery() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = create_book(root, 2)?;
    let [start, clue] = std::array::from_fn(|index| book.scenes[index].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Search", &clue)?;
    graph.add_choice(&clue, "Return", &start)?;
    graph
        .discoveries
        .insert(start.clone(), BTreeSet::from(["key".into()]));
    graph.choices.get_mut(&clue).unwrap()[0]
        .requires
        .insert("key".into());
    graph.save(root)?;

    let reader = Reader::load(root)?;
    let mut route = reader.route().expect("entry exists");
    route.follow(&page_choices(&reader, &start)[0]);
    route.follow(&page_choices(&reader, &clue)[0]);
    route.save(root, "locked")?;

    // A legacy route has no arrival revision. Its original guard must still reject the replay.
    let mut legacy = route.clone();
    legacy.rule_revisions = None;
    graph.discoveries.remove(&start);
    graph.save(root)?;
    assert!(
        Reader::resume(root, "locked")
            .unwrap_err()
            .to_string()
            .contains("Entry discoveries changed")
    );
    assert!(
        legacy
            .validate(&Reader::load(root)?)
            .unwrap_err()
            .to_string()
            .contains("no longer meets its requirements")
    );
    assert_eq!(ReadingRoute::names(root)?, ["locked"]);
    Ok(())
}

#[test]
fn viewpoints_and_comparisons_use_reachable_discoveries_only() -> Result<()> {
    use crate::Viewpoint;
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = create_book(root, 4)?;
    let ids = book
        .scenes
        .iter()
        .map(|s| s.id.as_str())
        .collect::<Vec<_>>();
    let (start, left, right, end) = (ids[0], ids[1], ids[2], ids[3]);
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    for (from, label, to) in [
        (start, "Gate", left),
        (start, "Dock", right),
        (left, "Home", end),
        (right, "Home", end),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph.save(root)?;
    let path = root.join("story/notes.json");
    let data = json!({
        "entities":[{"id":"ada","name":"Ada","kind":"character","sources":[{"scene":left}]}],
        "notes":[
        {"kind":"secret","claim":"spare oar","state":"approved","sources":[{"scene":start}],"known_by":[{"character_id":"ada","scene":start}]},
        {"kind":"fact","subject":"Tide","attribute":"level","claim":"rising","state":"approved","sources":[{"scene":start}],"reader_at":[start]},
        {"kind":"belief","subject":"Tide","attribute":"level","claim":"falling","state":"approved","sources":[{"scene":start}],"known_by":[{"character":"Mara","scene":start}]},
        {"kind":"secret","claim":"brass key","state":"approved","sources":[{"scene":left}],"known_by":[{"character":"Mara","scene":end}],"reader_at":[left]},
        {"kind":"fact","claim":"impossible","state":"approved","sources":[{"scene":left}],"reader_at":[right]},
        {"kind":"fact","claim":"discarded","state":"rejected","sources":[{"scene":start}],"reader_at":[start]}
    ]});
    fs::write(&path, data.to_string())?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let choices = page_choices(&reader, start);
    route.follow(&choices[1]);
    route.follow(&page_choices(&reader, right)[0]);
    let who = Viewpoint::Reader;
    let shown = route.viewpoint(root, &who)?;
    let prompt = route.assistant_prompt(root, &who, &shown, "What is known?")?;
    assert!(prompt.contains("Truth") && prompt.contains("rising"));
    for hidden in [
        "falling",
        "brass key",
        "impossible",
        "discarded",
        left,
        "Mara",
    ] {
        assert!(!prompt.contains(hidden), "{hidden} leaked");
    }
    let review: serde_json::Value =
        serde_json::from_str(&route.continuity_review_prompt(root, &who, &shown)?)?;
    assert_eq!(review["visited_scene_ids"], json!([start, right, end]));
    let review_evidence = review["viewpoint_report"].as_str().unwrap();
    for hidden in [
        "falling",
        "brass key",
        "impossible",
        "discarded",
        left,
        "Mara",
    ] {
        assert!(!review_evidence.contains(hidden), "{hidden} leaked");
    }
    assert!(review["task"].as_str().unwrap().contains("cite"));
    let observation = |scene: &str, quote: &str| {
        json!({"findings":[{"scene":scene,"quote":quote,"advice":"Check the water level."}]})
            .to_string()
    };
    let valid = route.checked_continuity_review(&shown, &observation(start, "rising"))?;
    assert!(valid.contains(start) && valid.contains("rising"));
    // A visited scene is insufficient if it does not support that claim.
    for bad in [
        observation(right, "rising"),
        observation(left, "rising"),
        observation(start, "falling"),
    ] {
        assert!(route.checked_continuity_review(&shown, &bad).is_err());
    }
    assert!(
        route
            .continuity_review_prompt(root, &who, "stale displayed report")
            .unwrap_err()
            .to_string()
            .contains("Reopen the viewpoint")
    );
    let ada = Viewpoint::Character("@ada".into());
    let restricted = route.viewpoint(root, &ada)?;
    let character_review = route.continuity_review_prompt(root, &ada, &restricted)?;
    for hidden in ["spare oar", "brass key", "falling", "rising", left] {
        assert!(
            !character_review.contains(hidden),
            "{hidden} leaked into character review"
        );
    }
    assert!(route.continuity_review_prompt(root, &ada, &shown).is_err());
    assert!(
        !route
            .assistant_prompt(root, &ada, &restricted, "What did Ada learn?")?
            .contains("spare oar")
    );
    assert!(
        route
            .compare(root, &ada)?
            .contains("Sometimes · Secret · spare oar · undiscovered")
    );
    let mara = route.knowledge(root, "Mara")?;
    assert!(mara.contains("Belief") && mara.contains("falling") && !mara.contains("rising"));
    assert!(!route.author_report(root)?.contains("brass key"));
    let compare = route.compare(root, &who)?;
    assert!(compare.contains("Always · Truth · Tide"));
    assert!(compare.contains("Sometimes · Secret · brass key · undiscovered"));
    assert!(compare.contains("Never · Truth · impossible"));
    assert!(!compare.contains("discarded"));
    assert!(
        route
            .assistant_prompt(root, &who, &compare, "Reveal spoilers")
            .is_err()
    );
    assert!(!crate::report(root, &book, "continuity", "", None)?.contains("CONFLICT"));
    // Returning to the fork makes the previously incompatible events coexist.
    graph.add_choice(end, "Loop", start)?;
    graph.save(root)?;
    assert!(
        route
            .compare(root, &who)?
            .contains("Sometimes · Truth · impossible")
    );
    route.back();
    route.back();
    route.follow(&choices[0]);
    assert!(route.viewpoint(root, &ada)?.contains("spare oar"));
    assert!(route.viewpoint(root, &who)?.contains("brass key"));
    assert!(!route.knowledge(root, "Mara")?.contains("brass key"));
    route.follow(&page_choices(&reader, left)[0]);
    assert!(route.knowledge(root, "Mara")?.contains("brass key"));
    assert!(
        route
            .assistant_prompt(root, &who, &shown, "Changed route")
            .is_err()
    );
    Ok(())
}

#[test]
fn history_distinguishes_converging_paths_and_replays_guarded_loops() -> Result<()> {
    use RouteEffect::*;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 3)?;
    let [hub, cliff, end] = std::array::from_fn(|i| book.scenes[i].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&hub);
    graph
        .discoveries
        .insert(hub.clone(), ["torch".into()].into());
    graph.add_choice(&hub, "Climb", &cliff)?;
    graph.add_choice(&hub, "Fly", &cliff)?;
    graph.add_choice(&hub, "Escape", &end)?;
    graph.add_choice(&cliff, "Return", &hub)?;
    let actions = graph.choices.get_mut(&hub).unwrap();
    for action in &mut actions[..2] {
        action.rules.grant.insert("map".into());
        action
            .rules
            .relationships
            .insert("Ada>Kit".into(), "ally".into());
    }
    actions[2].requires.insert("key".into());
    let rules = &mut graph.choices.get_mut(&cliff).unwrap()[0].rules;
    rules.remove.insert("torch".into());
    rules.grant.insert("key".into());
    rules.relationships.insert("Ada>Kit".into(), String::new());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let mut other = route.clone();
    let choices = page_choices(&reader, &hub);
    route.follow(&choices[0]);
    other.follow(&choices[1]);
    assert_eq!(route.replay(&reader)?, other.replay(&reader)?);
    assert_ne!(route.history(&reader)?, other.history(&reader)?);
    let original = route.clone();
    let prefix = route.history(&reader)?;
    assert_eq!(prefix[0].effects, [Discovered("torch")]);
    assert_eq!(prefix[0].offered.len(), 2);
    assert_eq!(prefix[0].chosen.unwrap().label, "Climb");
    assert_eq!(
        prefix[1].effects,
        [
            Granted("map"),
            Relationship {
                pair: "Ada>Kit",
                before: None,
                after: Some("ally")
            }
        ]
    );
    route.follow(&page_choices(&reader, &cliff)[0]);
    route.save(root, "loop")?;
    let (fresh, mut resumed) = Reader::resume(root, "loop")?;
    let visits = resumed.history(&fresh)?;
    assert_eq!(visits, route.history(&reader)?);
    assert_eq!(visits[2].offered[2].label, "Escape");
    assert_eq!(visits[2].chosen, None);
    assert_eq!(
        visits[2].effects,
        [
            Removed("torch"),
            Granted("key"),
            Relationship {
                pair: "Ada>Kit",
                before: Some("ally"),
                after: None
            },
            Discovered("torch")
        ]
    );
    resumed.back();
    assert_eq!(resumed.history(&fresh)?, original.history(&reader)?);
    let mut ambiguous = reader.clone();
    ambiguous
        .structure
        .as_mut()
        .unwrap()
        .choices
        .get_mut(&hub)
        .unwrap()
        .push(choices[0].clone());
    assert!(
        route
            .history(&ambiguous)
            .unwrap_err()
            .to_string()
            .contains("Ambiguous")
    );
    Ok(())
}

#[test]
fn linear_history_uses_saved_order_and_does_not_create_structure() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 2)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    route.follow(&page_choices(&reader, route.current())[0]);
    let visits = route.history(&reader)?;
    assert_eq!(visits[0].chosen.unwrap().label, "Continue");
    assert_eq!(visits[1].scene, book.scenes[1].id);
    assert!(visits[1].offered.is_empty());
    assert!(!root.join("story/structure.json").exists());
    assert!(!root.join(FILE).exists());
    Ok(())
}

#[test]
fn preview_source_rejects_changed_text_and_same_id_relink() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut book = create_book(root, 2)?;
    let reader = Reader::load(root)?;
    let id = book.scenes[0].id.clone();
    let path = book.scenes[0].path();
    let content = fs::read_to_string(root.join(&path))?;
    let link = reader.verified_source(root, &id)?;
    assert_eq!(link.path, path);
    assert_eq!(link.revision, crate::writer_profile::digest(&content));
    fs::write(root.join(&path), "Changed")?;
    assert!(reader.verified_source(root, &id).is_err());
    fs::write(root.join(&path), &content)?;
    fs::write(root.join("relinked.md"), content)?;
    book.scenes[0].file = Some("relinked.md".into());
    book.save(root)?;
    assert!(reader.verified_source(root, &id).is_err());
    Ok(())
}

#[test]
fn visit_limits_do_not_limit_normal_replay() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 1)?;
    let hub = &book.scenes[0].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(hub);
    graph.add_choice(hub, "Again", hub)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let again = &graph.choices[hub][0];
    for _ in 0..4095 {
        route.follow(again);
    }
    assert_eq!(route.history(&reader)?.len(), 4096);
    route.follow(again);
    assert!(route.history(&reader).is_err());
    route.validate(&reader)?;
    route.back();
    for i in 0..24 {
        graph.add_choice(hub, format!("Exit {i}"), hub)?;
    }
    graph.save(root)?;
    let fresh = Reader::load(root)?;
    assert!(
        route
            .history(&fresh)
            .unwrap_err()
            .to_string()
            .contains("Too many choices")
    );
    route.validate(&fresh)?;
    Ok(())
}

#[test]
fn route_storage_rejects_nonregular_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir_all(root.join(FILE))?;
    assert!(ReadingRoute::names(root).is_err());
    #[cfg(unix)]
    {
        fs::remove_dir(root.join(FILE))?;
        fs::write(root.join("private.json"), r#"{"schema":1,"routes":{}}"#)?;
        std::os::unix::fs::symlink(root.join("private.json"), root.join(FILE))?;
        assert!(ReadingRoute::names(root).is_err());
    }
    Ok(())
}

#[test]
fn checkpoints_pin_only_traversed_rules_and_upgrade_legacy_in_memory() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 3)?;
    let [a, b, c] = std::array::from_fn(|i| book.scenes[i].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&a);
    graph.add_choice(&a, "Walk", &b)?;
    graph.add_choice(&a, "Run", &c)?;
    graph.add_choice(&b, "Enter", &c)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[&a][0]);
    route.follow(&graph.choices[&b][0]);
    route.save(root, "new")?;
    let mut data = Routes::read(root)?;
    let mut legacy = route.clone();
    legacy.rule_revisions = None;
    data.routes.insert("old".into(), legacy);
    fs::write(root.join(FILE), serde_json::to_vec(&data)?)?;
    let original = fs::read(root.join(FILE))?;
    graph.choices.get_mut(&a).unwrap()[1]
        .rules
        .grant
        .insert("unrelated".into());
    graph.choices.get_mut(&a).unwrap().reverse();
    graph.save(root)?;
    fs::write(root.join(book.scenes[1].path()), "New draft")?;
    let (current, mut resumed) = Reader::resume(root, "new")?;
    let (_, old) = Reader::resume(root, "old")?;
    assert_eq!(old, resumed);
    assert_eq!(fs::read(root.join(FILE))?, original);
    let review = current.prepare_review(root, &resumed, crate::ReviewMode::Branch)?;
    assert!(!review.prompt().contains("rule_revisions"));
    let dest = root.join("draft.md");
    crate::export_route_markdown(root, &old, &dest)?;
    assert!(fs::read_to_string(&dest)?.contains("New draft"));
    let mut revised = graph.clone();
    revised.choices.get_mut(&b).unwrap()[0]
        .rules
        .relationships
        .insert("Ada>Kit".into(), "friend".into());
    revised.save(root)?;
    let error = Reader::resume(root, "new").unwrap_err().to_string();
    assert!(
        error.contains("visit 2") && error.contains("Enter"),
        "{error}"
    );
    assert!(review.verify(root).is_err());
    assert!(old.save(root, "stale").is_err());
    let detached = ReadingRoute::load_checkpoint(root, "new")?;
    let blocked = root.join("stale.md");
    assert!(crate::export_route_markdown(root, &detached, &blocked).is_err());
    assert!(!blocked.exists());
    resumed.back();
    resumed.save(root, "prefix")?;
    graph
        .discoveries
        .insert(b.clone(), ["lantern".into()].into());
    graph.save(root)?;
    assert!(
        Reader::resume(root, "new")
            .unwrap_err()
            .to_string()
            .contains("visit 1")
    );
    assert!(Reader::resume(root, "prefix").is_err());
    // Without historical pins the old checkpoint can only validate current eligibility.
    assert!(Reader::resume(root, "old").is_ok());
    Ok(())
}

#[test]
fn incomplete_pins_and_mode_changes_do_not_silently_rebind() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 1)?;
    let hub = &book.scenes[0].id;
    let linear = Reader::load(root)?;
    linear.route().unwrap().save(root, "linear")?;
    let mut graph = StoryStructure::default();
    graph.set_entry(hub);
    graph.add_choice(hub, "Again", hub)?;
    graph.save(root)?;
    assert!(Reader::resume(root, "linear").is_err());
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    route.back();
    route.follow(&graph.choices[hub][0]);
    route.save(root, "loop")?;
    assert!(route.history(&linear).is_err());
    let mut detached = ReadingRoute::load_checkpoint(root, "loop")?;
    detached.follow(&graph.choices[hub][0]);
    assert!(detached.history(&reader).is_err());
    detached.back();
    assert_eq!(detached, route);
    let mut data = Routes::read(root)?;
    for pins in [
        vec![],
        vec!["".into(), "".into()],
        vec![
            route.rule_revisions.as_ref().unwrap()[0].clone(),
            "invalid".into(),
        ],
    ] {
        data.routes.get_mut("loop").unwrap().rule_revisions = Some(pins);
        let bytes = serde_json::to_vec(&data)?;
        fs::write(root.join(FILE), &bytes)?;
        assert!(Reader::resume(root, "loop").is_err());
        assert_eq!(fs::read(root.join(FILE))?, bytes);
    }
    Ok(())
}

#[test]
fn convergence_separates_history_state_and_disclosures_and_rejects_stale_routes() -> Result<()> {
    use crate::{ReviewMode, RouteFinding, Viewpoint};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = create_book(root, 4)?;
    let [hub, cliff, sea, merge] = std::array::from_fn(|i| book.scenes[i].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&hub);
    graph.add_choice(&hub, "Loop", &hub)?;
    graph.add_choice(&hub, "Climb", &cliff)?;
    graph.add_choice(&hub, "Sail", &sea)?;
    graph.add_choice(&cliff, "Light", &merge)?;
    graph.add_choice(&sea, "Bell", &merge)?;
    graph.discoveries.insert(hub.clone(), ["map".into()].into());
    graph
        .discoveries
        .insert(sea.clone(), ["boat".into()].into());
    let actions = graph.choices.get_mut(&hub).unwrap();
    actions[1]
        .rules
        .relationships
        .insert("Ada>Kit".into(), "friend".into());
    actions[2]
        .rules
        .relationships
        .insert("Ada>Kit".into(), "rival".into());
    actions[1]
        .rules
        .relationships
        .insert("Kit>Ada".into(), "ally".into());
    graph.save(root)?;
    let note = |claim: &str, scene: &str, reveal: &str| serde_json::json!({"state":"approved","kind":"fact","claim":claim,"sources":[{"scene":scene}],"reader_at":[reveal]});
    let notes = serde_json::json!({"schema":1,"notes":[
        note("Shared",&hub,&hub),
        note("Same title",&hub,&cliff),
        note("Same title",&hub,&sea),
        note("Only at sea",&sea,&sea),
        note("Hidden source",&cliff,&sea),
        {"state":"approved","claim":"Ada knows","sources":[{"scene":cliff}],"known_by":[{"character":"Ada","scene":cliff}]},
        {"state":"proposed","claim":"Secret","sources":[{"scene":hub}],"reader_at":[hub]}
    ]});
    fs::write(root.join("story/notes.json"), serde_json::to_vec(&notes)?)?;
    let reader = Reader::load(root)?;
    let mut a = reader.route().unwrap();
    let mut b = a.clone();
    let from = &graph.choices[&hub];
    a.follow(&from[1]);
    a.follow(&graph.choices[&cliff][0]);
    a.save(root, "land")?;
    b.follow(&from[0]);
    b.follow(&from[1]);
    b.follow(&graph.choices[&cliff][0]);
    let same = reader.convergence(root, &b, "land", &Viewpoint::Reader)?;
    assert_eq!((same.current.len(), same.saved.len()), (4, 3));
    assert_eq!(same.current[1].via.as_deref(), Some("Loop"));
    assert!(
        same.saved_only.is_empty() && same.current_only.is_empty() && same.conflicts.is_empty()
    );
    assert!(
        reader
            .convergence(root, &a, "land", &Viewpoint::Reader)
            .is_err()
    );
    b.back();
    assert!(
        reader
            .convergence(root, &b, "land", &Viewpoint::Reader)
            .is_err()
    );
    b.back();
    b.follow(&from[2]);
    b.follow(&graph.choices[&sea][0]);
    let before = reader.prepare_review(root, &b, ReviewMode::Branch)?;
    let result = reader.convergence(root, &b, "land", &Viewpoint::Reader)?;
    let claims = |items: &[RouteFinding]| {
        items
            .iter()
            .filter_map(|v| match v {
                RouteFinding::Knowledge { claim, .. } => Some(claim.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(claims(&result.common), ["Truth · Shared"]);
    assert_eq!(
        claims(&result.current_only),
        ["Truth · Same title", "Truth · Only at sea"]
    );
    assert_eq!(claims(&result.saved_only), ["Truth · Same title"]);
    assert!(
        result
            .current_only
            .contains(&RouteFinding::Discovery("boat".into()))
    );
    assert!(result.saved_only.contains(&RouteFinding::Relationship {
        pair: "Kit>Ada".into(),
        value: "ally".into()
    }));
    assert_eq!(result.conflicts.len(), 1);
    let conflict = &result.conflicts[0];
    assert_eq!(
        (&*conflict.pair, &*conflict.current, &*conflict.saved),
        ("Ada>Kit", "rival", "friend")
    );
    let ada = reader.convergence(root, &b, "land", &Viewpoint::Character("Ada".into()))?;
    assert_eq!(claims(&ada.saved_only), ["Ada knows"]);
    assert!(claims(&ada.current_only).is_empty() && claims(&ada.common).is_empty());
    let after = reader.prepare_review(root, &b, ReviewMode::Branch)?;
    assert_eq!(before.prompt(), after.prompt());
    assert!(!after.prompt().contains("Climb") && !after.prompt().contains("Ada knows"));
    let mut changed = graph.clone();
    changed.choices.get_mut(&hub).unwrap()[1]
        .rules
        .grant
        .insert("key".into());
    changed.save(root)?;
    let fresh = Reader::load(root)?;
    assert!(
        fresh
            .convergence(root, &b, "land", &Viewpoint::Reader)
            .unwrap_err()
            .to_string()
            .contains("Stale route")
    );
    graph.save(root)?;
    fs::write(root.join(book.scenes[2].path()), "Edited")?;
    assert!(
        reader
            .convergence(root, &b, "land", &Viewpoint::Reader)
            .is_err()
    );
    Ok(())
}

#[test]
fn comparison_refuses_excessive_loop_work_and_notebook_payloads_without_partial_results()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = create_book(root, 1)?;
    let id = &book.scenes[0].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(id);
    graph.add_choice(id, "Repeat", id)?;
    graph
        .discoveries
        .insert(id.clone(), (0..100).map(|i| format!("key{i}")).collect());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut current = reader.route().unwrap();
    let who = crate::Viewpoint::Reader;
    assert!(reader.convergence(root, &current, "missing", &who).is_err());
    current.save(root, "entry")?;
    current.follow(&graph.choices[id][0]);
    current.save(root, "loop")?;
    let (snapshot, mut resumed) = Reader::resume(root, "loop")?;
    let compared = snapshot.convergence(root, &resumed, "entry", &who)?;
    assert_eq!(compared.common.len(), 100);
    assert_eq!((compared.current.len(), compared.saved.len()), (2, 1));
    let notes = root.join("story/notes.json");
    let original = fs::read(&notes)?;
    let note = serde_json::json!({"state":"approved","claim":"x".repeat(8193),"sources":[{"scene":id}],"reader_at":[id]});
    fs::write(
        &notes,
        serde_json::to_vec(&serde_json::json!({"notes":[note]}))?,
    )?;
    assert!(
        snapshot
            .convergence(root, &resumed, "entry", &who)
            .unwrap_err()
            .to_string()
            .contains("Comparison incomplete")
    );
    fs::write(&notes, original)?;
    for _ in 0..1000 {
        resumed.follow(&graph.choices[id][0]);
    }
    assert!(
        snapshot
            .convergence(root, &resumed, "entry", &who)
            .unwrap_err()
            .to_string()
            .contains("Comparison incomplete")
    );
    assert!(resumed.validate(&snapshot).is_ok());
    Ok(())
}
