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

    graph.discoveries.remove(&start);
    graph.save(root)?;
    assert!(
        Reader::resume(root, "locked")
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
