use anyhow::Result;
use qt_novel::{
    Book, ProseVariant, Reader, StoryStructure,
    story_context::{Evidence, Options, Request, Task},
    story_ledger::Audience,
};
use serde_json::json;
use std::{fs, path::Path};

fn fixture(root: &Path) -> Result<(Book, StoryStructure)> {
    let mut book = Book::create(root, "Crossing")?;
    for title in ["Search", "Walk", "Gate", "Future"] {
        book.add_scene(root, title)?;
    }
    let [start, search, walk, gate, future] = std::array::from_fn(|i| book.scenes[i].id.clone());
    for (scene, prose) in book.scenes.iter().zip([
        "The harbor waits.",
        "The search reveals a chart.",
        "The road is empty.",
        "The gate stands shut.",
        "The future contains the answer.",
    ]) {
        fs::write(root.join(scene.path()), prose)?;
    }
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Search the shed", &search)?;
    graph.add_choice(&start, "Take the road", &walk)?;
    graph.add_choice(&search, "Unlock the gate", &gate)?;
    graph.add_choice(&walk, "Reach the gate", &gate)?;
    graph.add_choice(&gate, "Return to harbor", &start)?;
    graph.add_choice(&gate, "Continue onward", &future)?;
    graph.choices.get_mut(&start).unwrap()[0]
        .rules
        .grant
        .insert("key".into());
    graph.choices.get_mut(&walk).unwrap()[0]
        .rules
        .remove
        .insert("key".into());
    graph.toggle_ending(&future)?;
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec(&json!({
            "schema":1,"entities":[],"relationships":[],"notes":[
                {"id":"past","kind":"fact","claim":"PAST-READER-FACT","state":"approved","sources":[{"scene":start}],"reader_at":[start]},
                {"id":"current","kind":"fact","claim":"CURRENT-READER-FACT","state":"approved","sources":[{"scene":gate}],"reader_at":[gate]},
                {"id":"future","kind":"fact","claim":"FUTURE-READER-FACT","state":"approved","sources":[{"scene":future}],"reader_at":[future]},
                {"id":"character","kind":"fact","claim":"CHARACTER-ONLY-FACT","state":"approved","sources":[{"scene":start}],"known_by":[{"character":"Mara","scene":start}]}
            ]
        }))?,
    )?;
    Ok((book, graph))
}

fn request(book: &Book, name: &str) -> Request {
    Request {
        options: Options {
            route: Some(name.into()),
            facts: true,
            ..Default::default()
        },
        path: book.scenes[3].path(),
        prose: "The gate stands shut.".into(),
        span: None,
        context_window: 32768,
        output_reserve: 1024,
    }
}

#[test]
fn merge_context_follows_saved_route_and_revalidates() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let reader = Reader::load(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;

    let mut a = reader.route().unwrap();
    a.follow(&graph.choices[start][0]);
    a.follow(&graph.choices[search][0]);
    a.save(root, "PRIVATE-SEARCH-ROUTE")?;
    let mut b = reader.route().unwrap();
    b.follow(&graph.choices[start][1]);
    b.follow(&graph.choices[walk][0]);
    b.save(root, "PRIVATE-WALK-ROUTE")?;
    let req = request(&book, "PRIVATE-SEARCH-ROUTE");
    let preview = req.preview(root)?;
    assert!(preview.prompt.contains("The search reveals a chart."));
    assert!(preview.prompt.contains("Search the shed"));
    assert!(preview.prompt.contains("Unlock the gate"));
    assert!(preview.prompt.contains("PAST-READER-FACT"));
    for hidden in [
        "PRIVATE-SEARCH-ROUTE",
        "The road is empty.",
        "CURRENT-READER-FACT",
        "FUTURE-READER-FACT",
        "CHARACTER-ONLY-FACT",
        "The future contains the answer.",
    ] {
        assert!(!preview.prompt.contains(hidden), "{hidden}");
    }
    let other = request(&book, "PRIVATE-WALK-ROUTE").preview(root)?;
    assert!(other.prompt.contains("The road is empty."));
    assert!(!other.prompt.contains("The search reveals a chart."));
    let mut wrong = req.clone();
    wrong.path = book.scenes[1].path();
    wrong.prose = "The search reveals a chart.".into();
    assert!(wrong.preview(root).is_err());
    for mode in 0..5 {
        let mut invalid = req.clone();
        match mode {
            0 => invalid.options.task = Task::Plan,
            1 => invalid.options.style = true,
            2 => invalid.options.summaries = true,
            3 => invalid.options.examples = true,
            _ => invalid.options.semantic = true,
        }
        assert!(invalid.preview(root).is_err());
    }
    let mut invalid = req.clone();
    invalid.options.audience = Audience::Narrator("Mara".into());
    assert!(invalid.preview(root).is_err());
    fs::write(root.join(book.scenes[1].path()), "Changed search")?;
    assert!(req.verify(root, &preview).is_err());
    fs::write(
        root.join(book.scenes[1].path()),
        "The search reveals a chart.",
    )?;
    let mut changed = graph.clone();
    changed.choices.get_mut(start).unwrap()[0]
        .rules
        .grant
        .clear();
    changed.save(root)?;
    assert!(req.verify(root, &preview).is_err());
    assert!(req.preview(root).is_err());

    Ok(())
}

#[test]
fn route_event_expansion_adds_only_the_previous_visit() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let opening = format!("Out of range. {}The harbor waits.", "風".repeat(710));
    fs::write(root.join(book.scenes[0].path()), &opening)?;
    let reader = Reader::load(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[start][0]);
    route.follow(&graph.choices[search][0]);
    route.save(root, "EVENT-ROUTE")?;

    let mut req = request(&book, "EVENT-ROUTE");
    req.options.query = "chart".into();
    req.options.facts = false;
    let preview = req.preview(root)?;
    let section = preview
        .sections
        .iter()
        .position(|s| s.text.contains("chart"))
        .unwrap();
    let event = preview
        .incoming_event(section)
        .expect("previous visit event");
    assert_eq!(event.kind(), Evidence::Transition { from: 1, to: 2 });
    assert!(!preview.prompt.contains("The harbor waits."));
    let expanded = req.expand(root, &preview, &event)?;
    let check = preview.evidence_check()?;
    assert!(!check.prompt.contains("The harbor waits."));
    assert!(!check.prompt.contains("EVENT-ROUTE"));
    let answer = r#"{"decision":"request","id":1,"reason":"Check the arrival."}"#;
    assert_eq!(
        req.resolve_evidence(root, &preview, answer)?,
        Some(("Check the arrival.".into(), expanded.clone()))
    );
    assert!(
        req.resolve_evidence(root, &preview, r#"{"decision":"keep"}"#)?
            .is_none()
    );
    for forged in [
        r#"{"decision":"request","id":0,"reason":"zero"}"#,
        r#"{"decision":"request","id":49,"reason":"unknown"}"#,
        r#"{"decision":"request","id":1,"reason":"yes","path":"future.md"}"#,
        r#"{"decision":"keep","id":1}"#,
    ] {
        assert!(req.resolve_evidence(root, &preview, forged).is_err());
    }
    let added = expanded.sections.last().unwrap();
    assert_eq!(added.text.chars().count(), 700);
    let end = opening.chars().count();
    assert_eq!(added.sources[0].span, Some([end - 700, end]));
    assert!(!expanded.prompt.contains("Out of range."));
    let mut selected = req.clone();
    selected.prose = "The gate".into();
    selected.span = Some([0, 8]);
    assert!(selected.expand(root, &preview, &event).is_err());
    assert!(selected.verify(root, &expanded).is_err());
    assert!(expanded.prompt.contains("The harbor waits."));
    assert!(expanded.prompt.contains("Search the shed"));
    assert_eq!(
        expanded.sections.last().unwrap().sources[0].path,
        book.scenes[0].path()
    );
    for private in [
        "The road is empty.",
        "Take the road",
        "EVENT-ROUTE",
        "key",
        "PAST-READER-FACT",
    ] {
        assert!(!expanded.prompt.contains(private));
    }
    assert!(expanded.incoming_event(section).is_none());
    assert!(req.expand(root, &expanded, &event).is_err());
    req.verify(root, &expanded)?;
    let mut forged = preview.clone();
    forged.sections[section].text = "Forged".into();
    assert!(req.expand(root, &forged, &event).is_err());
    let mut tight = req.clone();
    tight.context_window = expanded.estimated_input + req.output_reserve - 1;
    let small = tight.preview(root)?;
    assert!(small.evidence_check().is_ok());
    assert!(tight.resolve_evidence(root, &small, answer).is_err());
    tight.context_window = preview.estimated_input + req.output_reserve;
    assert!(tight.preview(root)?.evidence_check().is_err());
    tight.context_window = expanded.estimated_input + req.output_reserve - 1;
    assert!(
        tight
            .expand(root, &small, &small.incoming_event(section).unwrap())
            .is_err()
    );
    let mut filtered = req.clone();
    filtered
        .options
        .excluded
        .insert(expanded.sections.last().unwrap().key());
    assert!(filtered.preview(root)?.incoming_event(section).is_none());
    filtered.options.query.clear();
    filtered.options.excluded.clear();
    let all = filtered.preview(root)?;
    assert!((0..all.sections.len()).all(|i| all.incoming_event(i).is_none()));

    let lifetime = std::sync::Arc::new(());
    let mut active = req.clone();
    active.options.route = None;
    active.options.active = Some(qt_novel::story_context::ActiveRoute::new(
        root,
        std::sync::Arc::new(reader),
        route,
        &lifetime,
    ));
    let live = active.preview(root)?;
    let action = live.incoming_event(section).unwrap();
    assert!(active.expand(root, &live, &event).is_err());
    let shown = active.expand(root, &live, &action)?;
    drop(lifetime);
    assert!(active.accept(root, &shown, "test").is_err());
    filtered.options.audience = Audience::Character("Mara".into());
    let character = filtered.preview(root)?;
    assert!(character.evidence_check().is_err());
    assert!((0..character.sections.len()).all(|i| character.incoming_event(i).is_none()));
    fs::write(root.join(book.scenes[0].path()), "An edited opening.")?;
    assert!(req.resolve_evidence(root, &preview, answer).is_err());
    let fresh = req.preview(root)?;
    assert!(req.expand(root, &fresh, &event).is_err());
    assert!(req.accept(root, &expanded, "stale").is_err());
    Ok(())
}

#[test]
fn loop_context_uses_arrival_prose_instead_of_original_source() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let reader = Reader::load(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;
    let gate = &book.scenes[3].id;
    let mut base = reader.route().unwrap();
    base.follow(&graph.choices[start][1]);
    base.follow(&graph.choices[walk][0]);
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    keyed.follow(&graph.choices[start][0]);
    keyed.follow(&graph.choices[search][0]);
    let ticket = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "The key opens the gate.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &ticket)?;
    keyed.save(root, "alternate")?;
    assert!(request(&book, "alternate").preview(root).is_err());
    keyed.follow(&graph.choices[gate][0]);
    keyed.follow(&graph.choices[start][1]);
    keyed.follow(&graph.choices[walk][0]);
    keyed.save(root, "loop")?;
    let mut req = request(&book, "loop");
    let mut search = req.clone();
    search.options.semantic = true;
    search.options.query = "lock".into();
    let corpus = search.preview(root)?.review.unwrap();
    let variant = corpus
        .passages()
        .iter()
        .find(|p| p.text == "The key opens the gate.")
        .unwrap();
    assert!(variant.sources.is_empty());
    assert!(variant.kind.contains("visit 3"));
    let ranked = corpus.rank("local".into(), |_, _| Ok(vec![1.]))?;
    search.options.ranking = Some(std::sync::Arc::new(ranked.select([variant.key()].into())));
    let selected = search.preview(root)?;
    assert!(selected.prompt.contains("The key opens the gate."));
    assert!(!selected.prompt.contains("The road is empty."));
    let preview = req.preview(root)?;
    assert!(preview.prompt.contains("The key opens the gate."));
    assert!(preview.prompt.contains("Return to harbor"));
    assert!(preview.prompt.contains("Search the shed"));
    assert!(preview.prompt.contains("Take the road"));
    let repeated: Vec<_> = preview
        .sections
        .iter()
        .enumerate()
        .filter(|(_, part)| part.text == "The harbor waits.")
        .collect();
    assert_eq!(repeated.len(), 2);
    assert_ne!(repeated[0].1.key(), repeated[1].1.key());
    assert!(preview.expansion(repeated[0].0, 0).is_none());
    let mut excluded = req.clone();
    excluded.options.excluded.insert(repeated[0].1.key());
    let revised = excluded.preview(root)?;
    assert!(revised.prompt.contains("Search the shed"));
    assert!(!revised.prompt.contains("Take the road"));
    assert!(preview.prompt.contains("The gate stands shut."));
    let index = preview
        .sections
        .iter()
        .position(|s| s.text.contains("The key opens the gate."))
        .unwrap();
    assert!(preview.expansion(index, 0).is_none());
    let mut history = req.clone();
    history.options.query = "harbor waits".into();
    let matches = history.preview(root)?;
    assert!(
        (0..matches.sections.len()).all(|i| matches.incoming_event(i).is_none()),
        "the previous variant belongs to the working file"
    );
    let mut onward = keyed.clone();
    onward.follow(&graph.choices[gate][1]);
    onward.save(root, "beyond")?;
    history.options.route = Some("beyond".into());
    history.path = book.scenes[4].path();
    history.prose = "The future contains the answer.".into();
    let visits = history.preview(root)?;
    let occurrence = visits
        .sections
        .iter()
        .position(|s| s.kind.starts_with("Visit 4 "))
        .unwrap();
    let event = visits.incoming_event(occurrence).unwrap();
    let outcome = history.expand(root, &visits, &event)?;
    assert!(outcome.prompt.contains("The key opens the gate."));
    assert!(!outcome.prompt.contains("The gate stands shut."));
    assert!(outcome.sections.last().unwrap().sources.is_empty());
    req.options.facts = false;
    assert!(req.verify(root, &preview).is_err());
    assert!(reader.variant(gate).is_some());
    Ok(())
}

#[test]
fn route_search_expansion_and_replies_are_bound_to_the_reviewed_checkpoint() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let [start, search, walk, gate] = std::array::from_fn(|i| &book.scenes[i].id);
    let passage = format!(
        "Earlier map. {}İnlet tide. {}",
        "風".repeat(800),
        "z".repeat(890)
    );
    fs::write(root.join(book.scenes[1].path()), passage)?;
    fs::write(root.join("style.md"), "PRIVATE author rule")?;
    let reader = Reader::load(root)?;
    for (name, step, from) in [("left", 0, search), ("right", 1, walk)] {
        let mut route = reader.route().unwrap();
        route.follow(&graph.choices[start][step]);
        route.follow(&graph.choices[from][0]);
        route.save(root, name)?;
    }
    assert_eq!(
        qt_novel::ReadingRoute::names_at(root, gate)?,
        ["left", "right"]
    );
    assert!(qt_novel::ReadingRoute::names_at(root, walk)?.is_empty());
    let mut req = request(&book, "left");
    req.options.facts = false;
    req.options.query = "TIDE".into();
    let base = req.preview(root)?;
    assert!(!base.prompt.contains("PRIVATE author rule"));
    assert!(!base.prompt.contains("Earlier map."));
    let index = base
        .sections
        .iter()
        .position(|s| s.text.contains("İnlet tide."))
        .unwrap();
    let link = base.expansion(index, 0).unwrap();
    let expanded = req.expand(root, &base, &link)?;
    assert!(expanded.is_expanded(expanded.sections.len() - 1));
    assert!(expanded.estimated_input <= expanded.input_limit);
    let other = request(&book, "right");
    assert!(other.expand(root, &base, &link).is_err());
    assert!(other.accept(root, &expanded, "suggestion").is_err());
    fs::write(root.join(book.scenes[1].path()), "Changed")?;
    assert!(req.accept(root, &expanded, "suggestion").is_err());
    Ok(())
}

#[test]
fn a_loop_does_not_reintroduce_unselected_or_replaced_working_text() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    for (scene, choice) in [(0, 0), (1, 0), (3, 0), (0, 1), (2, 0)] {
        route.follow(&graph.choices[&book.scenes[scene].id][choice]);
    }
    route.save(root, "loop")?;
    let mut req = request(&book, "loop");
    req.options.facts = false;
    req.span = Some([0, 8]);
    req.prose = "The gate".into();
    let selection = req.preview(root)?;
    assert!(!selection.prompt.contains("stands shut"));
    req.span = None;
    req.prose = "An unsaved ending".into();
    let draft = req.preview(root)?;
    assert!(draft.prompt.contains("An unsaved ending"));
    assert!(!draft.prompt.contains("stands shut"));
    assert!(req.verify(root, &selection).is_err());
    req.options.semantic = true;
    req.options.query = "gate".into();
    for span in [None, Some([0, 8])] {
        req.span = span;
        if span.is_some() {
            req.prose = "The gate".into();
        }
        let review = req.preview(root)?.review.unwrap();
        for line in review.passages() {
            assert!(!line.text.contains("stands shut"));
            assert!(line.sources.iter().all(|s| s.path != req.path));
        }
    }
    Ok(())
}

#[test]
fn shared_context_projects_only_common_evidence_and_revalidates_both_routes() -> Result<()> {
    use qt_novel::story_context::ActiveRoute;
    use std::sync::Arc;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec(&json!({
            "schema":1,"entities":[],"relationships":[],"notes":[
                {"id":"common","kind":"fact","claim":"COMMON-FACT","state":"approved","sources":[{"scene":start}],"reader_at":[start]},
                {"id":"search","kind":"fact","claim":"SEARCH-FACT","state":"approved","sources":[{"scene":search}],"reader_at":[search]},
                {"id":"walk","kind":"fact","claim":"WALK-FACT","state":"approved","sources":[{"scene":walk}],"reader_at":[walk]}
            ]
        }))?,
    )?;
    let reader = Arc::new(Reader::load(root)?);
    let mut a = reader.route().unwrap();
    a.follow(&graph.choices[start][0]);
    a.follow(&graph.choices[search][0]);
    let mut b = reader.route().unwrap();
    b.follow(&graph.choices[start][1]);
    b.follow(&graph.choices[walk][0]);
    b.save(root, "PRIVATE-SECOND")?;
    let lifetime = Arc::new(());
    let active = ActiveRoute::new(root, reader.clone(), a, &lifetime);
    let mut req = request(&book, "unused");
    req.options.route = None;
    req.options.active = Some(active);
    req.options.shared_with = Some("PRIVATE-SECOND".into());
    let ledger_before = fs::read(root.join("story/notes.json"))?;
    let preview = req.preview(root)?;
    assert!(preview.prompt.contains("The harbor waits."));
    assert!(preview.prompt.contains("COMMON-FACT"));
    assert!((0..preview.sections.len()).all(|i| preview.incoming_event(i).is_none()));
    for hidden in [
        "PRIVATE-SECOND",
        "Search the shed",
        "Take the road",
        "Unlock the gate",
        "Reach the gate",
        "The search reveals a chart.",
        "The road is empty.",
        "SEARCH-FACT",
        "WALK-FACT",
    ] {
        assert!(!preview.prompt.contains(hidden), "{hidden}");
    }
    assert!(
        preview.divergent[0]
            .iter()
            .any(|s| s.contains("SEARCH-FACT"))
    );
    assert!(preview.divergent[1].iter().any(|s| s.contains("WALK-FACT")));
    assert!((0..preview.sections.len()).all(|i| preview.expansion(i, 0).is_none()));
    assert_eq!(fs::read(root.join("story/notes.json"))?, ledger_before);
    for (index, original) in [
        (1, "The search reveals a chart."),
        (2, "The road is empty."),
    ] {
        fs::write(root.join(book.scenes[index].path()), "Changed source")?;
        assert!(req.verify(root, &preview).is_err());
        fs::write(root.join(book.scenes[index].path()), original)?;
    }
    let other = tempfile::tempdir()?;
    fixture(other.path())?;
    assert!(req.verify(other.path(), &preview).is_err());
    drop(lifetime);
    assert!(req.verify(root, &preview).is_err());
    Ok(())
}

#[test]
fn shared_context_rejects_duplicate_paths_and_mismatched_endpoints() -> Result<()> {
    use qt_novel::story_context::ActiveRoute;
    use std::sync::Arc;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let reader = Arc::new(Reader::load(root)?);
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[start][0]);
    route.follow(&graph.choices[search][0]);
    route.save(root, "same")?;
    let lifetime = Arc::new(());
    let mut req = request(&book, "same");
    req.options.route = None;
    req.options.active = Some(ActiveRoute::new(
        root,
        reader.clone(),
        route.clone(),
        &lifetime,
    ));
    req.options.shared_with = Some("same".into());
    assert!(req.preview(root).is_err());
    let mut early = reader.route().unwrap();
    early.follow(&graph.choices[start][0]);
    early.save(root, "early")?;
    req.options.shared_with = Some("early".into());
    assert!(req.preview(root).is_err());
    Ok(())
}

#[test]
fn active_first_visit_needs_no_checkpoint_or_context_files() -> Result<()> {
    use qt_novel::story_context::ActiveRoute;
    use std::sync::Arc;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, _) = fixture(root)?;
    let reader = Arc::new(Reader::load(root)?);
    let route = reader.route().unwrap();
    let lifetime = Arc::new(());
    let mut req = request(&book, "unused");
    req.options.route = None;
    req.options.facts = false;
    req.options.active = Some(ActiveRoute::new(root, reader, route, &lifetime));
    req.path = book.scenes[0].path();
    req.prose = "The harbor waits.".into();
    let preview = req.preview(root)?;
    assert!(preview.prompt.contains("The harbor waits."));
    req.verify(root, &preview)?;
    assert!(!root.join(".qt/reading-routes.json").exists());
    assert!(!root.join(".qt/novelist").exists());
    drop(lifetime);
    assert!(req.verify(root, &preview).is_err());
    Ok(())
}

#[test]
fn saved_shared_routes_do_not_merge_independent_same_text_facts() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec(&json!({
            "schema":1,"entities":[],"relationships":[],"notes":[
                {"id":"one","kind":"fact","claim":"SAME WORDS DISTINCT FACTS","state":"approved","sources":[{"scene":search}],"reader_at":[search]},
                {"id":"two","kind":"fact","claim":"SAME WORDS DISTINCT FACTS","state":"approved","sources":[{"scene":walk}],"reader_at":[walk]}
            ]
        }))?,
    )?;
    fs::write(
        root.join(book.scenes[0].path()),
        format!("Common line. {}", "朝".repeat(890)),
    )?;
    let reader = Reader::load(root)?;
    let mut a = reader.route().unwrap();
    a.follow(&graph.choices[start][0]);
    a.follow(&graph.choices[search][0]);
    a.save(root, "a")?;
    let mut b = reader.route().unwrap();
    b.follow(&graph.choices[start][1]);
    b.follow(&graph.choices[walk][0]);
    b.save(root, "b")?;
    let mut prompts = Vec::new();
    for (primary, secondary) in [("a", "b"), ("b", "a")] {
        let mut req = request(&book, primary);
        req.options.shared_with = Some(secondary.into());
        let preview = req.preview(root)?;
        assert!(!preview.prompt.contains("SAME WORDS DISTINCT FACTS"));
        let (index, _) = preview
            .sections
            .iter()
            .enumerate()
            .find(|(_, s)| s.kind == "Shared earlier passage")
            .unwrap();
        let expanded = req.expand(root, &preview, &preview.expansion(index, 0).unwrap())?;
        assert!(expanded.prompt.contains("Common line."));
        assert!(!expanded.prompt.contains("SAME WORDS DISTINCT FACTS"));
        prompts.push(expanded.prompt);
        assert!(
            preview
                .divergent
                .iter()
                .all(|side| side.iter().any(|s| s.contains("SAME WORDS DISTINCT FACTS")))
        );
    }
    assert_eq!(prompts[0], prompts[1]);
    Ok(())
}

#[test]
fn shared_routes_do_not_reveal_different_renderings_of_a_prior_scene() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;
    let gate = &book.scenes[3].id;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    base.follow(&graph.choices[start][1]);
    base.follow(&graph.choices[walk][0]);
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    keyed.follow(&graph.choices[start][0]);
    keyed.follow(&graph.choices[search][0]);
    let ticket = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "The key opens the gate.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &ticket)?;
    keyed.follow(&graph.choices[gate][1]);
    base.follow(&graph.choices[gate][1]);
    keyed.save(root, "keyed")?;
    base.save(root, "unkeyed")?;
    let mut req = request(&book, "keyed");
    req.path = book.scenes[4].path();
    req.prose = "The future contains the answer.".into();
    req.options.shared_with = Some("unkeyed".into());
    let preview = req.preview(root)?;
    for hidden in [
        "The key opens the gate.",
        "The gate stands shut.",
        "The search reveals a chart.",
        "The road is empty.",
    ] {
        assert!(!preview.prompt.contains(hidden), "{hidden}");
    }
    assert!((0..preview.sections.len()).all(|i| preview.expansion(i, 0).is_none()));
    assert!(reader.variant(gate).is_some());
    Ok(())
}

#[test]
fn character_context_uses_only_earlier_on_route_knowledge() -> Result<()> {
    use qt_novel::story_context::ActiveRoute;
    use qt_novel::story_ledger::Audience;
    use std::sync::Arc;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let start = &book.scenes[0].id;
    let search = &book.scenes[1].id;
    let walk = &book.scenes[2].id;
    let gate = &book.scenes[3].id;
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec(&json!({
            "schema":1,"entities":[],"relationships":[],"notes":[
                {"id":"known","kind":"fact","claim":"MARA-PAST","state":"approved","sources":[{"scene":start}],"known_by":[{"character":"Mara","scene":start}]},
                {"id":"reader","kind":"fact","claim":"READER-ONLY","state":"approved","sources":[{"scene":start}],"reader_at":[start]},
                {"id":"jo","kind":"fact","claim":"JO-ONLY","state":"approved","sources":[{"scene":start}],"known_by":[{"character":"Jo","scene":start}]},
                {"id":"search","kind":"fact","claim":"MARA-SEARCH","state":"approved","sources":[{"scene":search}],"known_by":[{"character":"Mara","scene":search}]},
                {"id":"walk","kind":"fact","claim":"MARA-WALK","state":"approved","sources":[{"scene":walk}],"known_by":[{"character":"Mara","scene":walk}]},
                {"id":"current","kind":"fact","claim":"MARA-CURRENT","state":"approved","sources":[{"scene":gate}],"known_by":[{"character":"Mara","scene":gate}]}
            ]
        }))?,
    )?;
    let reader = Arc::new(Reader::load(root)?);
    let mut a = reader.route().unwrap();
    a.follow(&graph.choices[start][0]);
    a.follow(&graph.choices[search][0]);
    a.save(root, "a")?;
    let mut b = reader.route().unwrap();
    b.follow(&graph.choices[start][1]);
    b.follow(&graph.choices[walk][0]);
    b.save(root, "b")?;
    let mut req = request(&book, "a");
    req.options.audience = Audience::Character("Mara".into());
    let saved = req.preview(root)?;
    assert!(saved.prompt.contains("MARA-PAST"));
    assert!(saved.prompt.contains("MARA-SEARCH"));
    for hidden in [
        "READER-ONLY",
        "JO-ONLY",
        "MARA-WALK",
        "MARA-CURRENT",
        "The search reveals a chart.",
        "The road is empty.",
    ] {
        assert!(!saved.prompt.contains(hidden), "{hidden}");
    }
    assert!((0..saved.sections.len()).all(|i| saved.expansion(i, 0).is_none()));
    let mut no_facts = req.clone();
    no_facts.options.facts = false;
    let working = no_facts.preview(root)?;
    assert!(working.prompt.contains("The gate stands shut."));
    assert!(!working.prompt.contains("MARA-PAST"));
    assert!(!working.prompt.contains("MARA-SEARCH"));
    assert!(!working.prompt.contains("The search reveals a chart."));
    let mut jo = req.clone();
    jo.options.audience = Audience::Character("Jo".into());
    assert!(jo.verify(root, &saved).is_err());
    let jo_preview = jo.preview(root)?;
    assert!(jo_preview.prompt.contains("JO-ONLY"));
    assert!(!jo_preview.prompt.contains("MARA-PAST"));
    let lifetime = Arc::new(());
    let mut active = req.clone();
    active.options.route = None;
    active.options.active = Some(ActiveRoute::new(root, reader, a, &lifetime));
    let active_preview = active.preview(root)?;
    assert!(active_preview.prompt.contains("MARA-SEARCH"));
    active.options.shared_with = Some("b".into());
    let shared = active.preview(root)?;
    assert!(shared.prompt.contains("MARA-PAST"));
    assert!(!shared.prompt.contains("MARA-SEARCH"));
    assert!(!shared.prompt.contains("MARA-WALK"));
    assert!((0..shared.sections.len()).all(|i| shared.expansion(i, 0).is_none()));
    let mut query = req.clone();
    query.options.query = "chart".into();
    assert!(query.preview(root).is_err());
    for task in [Task::LineEdit, Task::Review] {
        let mut valid = req.clone();
        valid.options.task = task;
        assert!(valid.preview(root)?.prompt.contains("MARA-SEARCH"));
    }
    for task in [Task::Plan, Task::Style, Task::Pacing] {
        let mut invalid = req.clone();
        invalid.options.task = task;
        assert!(invalid.preview(root).is_err());
    }
    for flag in 0..4 {
        let mut invalid = req.clone();
        match flag {
            0 => invalid.options.style = true,
            1 => invalid.options.examples = true,
            2 => invalid.options.summaries = true,
            _ => invalid.options.semantic = true,
        }
        assert!(invalid.preview(root).is_err());
    }
    Ok(())
}

#[test]
fn semantic_search_intersects_before_embedding_and_binds_both_arrivals() -> Result<()> {
    use qt_novel::story_context::ActiveRoute;
    use std::sync::Arc;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let reader = Arc::new(Reader::load(root)?);
    let start = &book.scenes[0].id;
    let mut a = reader.route().unwrap();
    a.follow(&graph.choices[start][0]);
    a.follow(&graph.choices[&book.scenes[1].id][0]);
    a.save(root, "shed")?;
    let mut b = reader.route().unwrap();
    b.follow(&graph.choices[start][1]);
    b.follow(&graph.choices[&book.scenes[2].id][0]);
    b.save(root, "road")?;
    let mut req = request(&book, "shed");
    req.options.semantic = true;
    req.options.query = "port".into();
    let single = req.preview(root)?.review.unwrap();
    assert_eq!(
        single
            .passages()
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        ["The search reveals a chart.", "The harbor waits."]
    );
    let lifetime = Arc::new(());
    req.options.active = Some(ActiveRoute::new(root, reader, a, &lifetime));
    req.options.route = None;
    req.options.shared_with = Some("road".into());
    let shared = req.preview(root)?;
    let mut embedded = vec![];
    let rank = shared.review.unwrap().rank("local".into(), |text, _| {
        embedded.push(text.to_owned());
        Ok(vec![1.])
    })?;
    assert_eq!(embedded, ["port", "The harbor waits."]);
    let hit = rank.candidates().next().unwrap();
    assert_eq!(hit.sources[0].span, Some([0, 17]));
    req.options.ranking = Some(Arc::new(rank.clone()));
    assert!(!req.preview(root)?.prompt.contains("The harbor waits."));
    req.options.ranking = Some(Arc::new(rank.select([hit.key()].into())));
    let shown = req.preview(root)?;
    assert!(shown.prompt.contains("The harbor waits."));
    for hidden in ["visit 1", "shed", "road", "chart", "chose"] {
        assert!(!shown.prompt.contains(hidden));
    }
    let mut swapped = req.clone();
    swapped.options.active = None;
    swapped.options.route = Some("road".into());
    swapped.options.shared_with = Some("shed".into());
    assert!(
        swapped
            .preview(root)
            .unwrap_err()
            .to_string()
            .contains("Semantic sources changed")
    );
    drop(lifetime);
    assert!(req.verify(root, &shown).is_err());
    Ok(())
}

#[test]
fn related_lines_beyond_the_exact_excerpt_remain_selectable() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = fixture(root)?;
    let opening = &book.scenes[0];
    fs::write(
        root.join(opening.path()),
        format!("Port at sunrise.\n{}\nPort at sunset.", "x".repeat(800)),
    )?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[&opening.id][1]);
    route.follow(&graph.choices[&book.scenes[2].id][0]);
    route.save(root, "walk")?;
    let mut req = request(&book, "walk");
    req.options.query = "port".into();
    req.options.semantic = true;
    let shown = req.preview(root)?;
    assert!(shown.prompt.contains("Port at sunrise."));
    assert!(!shown.prompt.contains("Port at sunset."));
    let rank = shown
        .review
        .unwrap()
        .rank("test".into(), |_, _| Ok(vec![1.]))?;
    assert!(!rank.candidates().any(|s| s.text.contains("sunrise")));
    assert!(rank.candidates().any(|s| s.text.contains("sunset")));
    Ok(())
}
