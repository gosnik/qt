use anyhow::Result;
use qt_novel::{
    Book, Choice, PlayPolicy, ProseVariant, Reader, ReaderPage, ReadingRoute, ReviewMode,
    StoryStructure, export_interactive_html, export_reader_package, export_route_markdown,
    load_reader_package,
};
use std::{fs, path::Path};

const BASE: &str = "The bridge is empty.";
const ALTERNATE: &str = "The key turns the bridge lights on.";
const PRIVATE: &str = "PRIVATE AUTHOR NOTE: the ferryman is a decoy";

fn choices(reader: &Reader, route: &ReadingRoute) -> Vec<Choice> {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("expected scene page")
    };
    choices
}

fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let choice = choices(reader, route)
        .into_iter()
        .find(|choice| choice.label == label)
        .unwrap_or_else(|| panic!("missing choice {label}"));
    route.follow(&choice);
}

fn book(root: &Path) -> Result<(Book, String, String)> {
    let mut book = Book::create(root, "Conditional crossing")?;
    book.add_scene(root, "Bridge")?;
    book.add_scene(root, "Ending")?;
    let start = book.scenes[0].id.clone();
    let bridge = book.scenes[1].id.clone();
    let ending = book.scenes[2].id.clone();
    fs::write(root.join(book.scenes[0].path()), "At the gate.")?;
    fs::write(root.join(book.scenes[1].path()), BASE)?;
    fs::write(root.join(book.scenes[2].path()), "Home.")?;

    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Take the key", &bridge)?;
    graph.add_choice(&start, "Leave the key", &bridge)?;
    graph.add_choice(&bridge, "Return", &start)?;
    graph.add_choice(&bridge, "Finish", &ending)?;
    graph.choices.get_mut(&start).unwrap()[0]
        .rules
        .grant
        .insert("key".into());
    graph.choices.get_mut(&bridge).unwrap()[0]
        .rules
        .remove
        .insert("key".into());
    graph.endings.insert(ending);
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        format!(r#"{{"notes":[{{"claim":"{PRIVATE}"}}]}}"#),
    )?;
    Ok((book, start, bridge))
}

#[test]
fn conditional_prose_is_deterministic_across_routes_publication_and_cleanup() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let (book, _start, bridge) = book(root)?;
    let reader = Reader::load(root)?;

    // Save the opposite arrival first: it has no key, so it must retain base prose.
    let mut base_arrival = reader.route().unwrap();
    take(&reader, &mut base_arrival, "Leave the key");
    base_arrival.save(root, "without-key")?;
    assert_eq!(base_arrival.rendered(&reader)?, vec!["At the gate.", BASE]);

    // The same scene reached with the key is the other real arrival reviewed for approval.
    let mut keyed_arrival = reader.route().unwrap();
    take(&reader, &mut keyed_arrival, "Take the key");
    let preview = reader.preview_variant(
        root,
        &keyed_arrival,
        "without-key",
        ProseVariant {
            flag: "key".into(),
            markdown: ALTERNATE.into(),
        },
    )?;
    assert_eq!(
        preview.passages(),
        [("Current path", ALTERNATE), ("without-key", BASE)]
    );
    let reader = reader.approve_variant(root, &preview)?;
    assert_eq!(reader.variant(&bridge).unwrap().markdown, ALTERNATE);

    // A loop visits Bridge twice under opposite flag states; Back restores the prior arrival.
    take(&reader, &mut keyed_arrival, "Return");
    take(&reader, &mut keyed_arrival, "Leave the key");
    assert_eq!(
        keyed_arrival.rendered(&reader)?,
        vec!["At the gate.", ALTERNATE, "At the gate.", BASE]
    );
    let mixed = reader.prepare_review(root, &keyed_arrival, ReviewMode::Branch)?;
    assert!(mixed.prompt().contains(BASE) && mixed.prompt().contains(ALTERNATE));
    let finding = mixed.parse(
        &serde_json::json!({"findings":[{"visit":2,"scene":bridge,
        "quote":"bridge","advice":"Change this shared word.","replacement":"crossing"}]})
        .to_string(),
    )?;
    assert!(
        finding[0]
            .approve(root, qt_novel::ReviewDecision::Replace)
            .is_err()
    );
    assert_eq!(fs::read_to_string(root.join(book.scenes[1].path()))?, BASE);
    keyed_arrival.back();
    assert_eq!(keyed_arrival.current(), book.scenes[0].id);
    take(&reader, &mut keyed_arrival, "Take the key");
    assert_eq!(keyed_arrival.rendered(&reader)?.last(), Some(&ALTERNATE));
    keyed_arrival.save(root, "loop")?;
    let (resumed, resumed_route) = Reader::resume(root, "loop")?;
    assert_eq!(resumed_route.rendered(&resumed)?.last(), Some(&ALTERNATE));

    // Review sees route-rendered public prose, never notebook-only guidance.
    let review = resumed.prepare_review(root, &resumed_route, ReviewMode::Branch)?;
    assert!(review.prompt().contains(ALTERNATE));
    assert!(!review.prompt().contains(PRIVATE));
    assert!(!review.prompt().contains(BASE));

    let output = tempfile::tempdir()?;
    let output = output.path();
    let route_markdown = output.join("route.md");
    let html = output.join("crossing.html");
    let package_root = output.join("reader");
    export_route_markdown(root, &resumed_route, &route_markdown)?;
    export_interactive_html(root, "crossing", &html)?;
    export_reader_package(root, "crossing", &package_root)?;
    assert!(fs::read_to_string(&route_markdown)?.contains(ALTERNATE));
    let package = load_reader_package(&package_root)?;
    let scene = package
        .scenes
        .iter()
        .find(|scene| scene.id == bridge)
        .unwrap();
    assert_eq!(scene.variant.as_ref().unwrap().flag, "key");
    assert_eq!(scene.variant.as_ref().unwrap().markdown, ALTERNATE);
    let html_output = fs::read_to_string(&html)?;
    assert!(html_output.contains(ALTERNATE));
    for public in [
        fs::read_to_string(&route_markdown)?,
        html_output,
        fs::read_to_string(package_root.join("reader-package.json"))?,
        fs::read_to_string(package_root.join(format!("manuscript/{bridge}.md")))?,
    ] {
        assert!(!public.contains(PRIVATE));
    }

    // Editing the base invalidates the approval before either rendered route or export can use it.
    fs::write(root.join(book.scenes[1].path()), "Edited base passage.")?;
    let stale = Reader::load(root)?;
    assert!(resumed_route.rendered(&stale).is_err());
    assert!(export_route_markdown(root, &resumed_route, &output.join("stale.md")).is_err());
    assert!(export_interactive_html(root, "stale", &output.join("stale.html")).is_err());
    assert!(export_reader_package(root, "stale", &output.join("stale-reader")).is_err());

    // Removing the invalidated approval restores ordinary base prose and leaves no variant behind.
    let cleaned = stale.remove_variant(root, &resumed_route)?;
    assert!(cleaned.variant(&bridge).is_none());
    assert_eq!(
        resumed_route.rendered(&cleaned)?.last(),
        Some(&"Edited base passage.")
    );
    export_route_markdown(root, &resumed_route, &output.join("clean.md"))?;
    Ok(())
}

#[test]
fn approval_needs_opposite_paths_and_the_same_saved_graph() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let (_, _, bridge) = book(root)?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    take(&reader, &mut base, "Leave the key");
    base.save(root, "ordinary")?;
    let mut alternate = reader.route().unwrap();
    take(&reader, &mut alternate, "Take the key");
    let variant = ProseVariant {
        flag: "key".into(),
        markdown: ALTERNATE.into(),
    };
    assert!(
        reader
            .preview_variant(root, &base, "ordinary", variant.clone())
            .is_err()
    );
    let ticket = reader.preview_variant(root, &alternate, "ordinary", variant.clone())?;
    let other = reader.preview_variant(
        root,
        &alternate,
        "ordinary",
        ProseVariant {
            markdown: "An independent edit.".into(),
            ..variant
        },
    )?;
    let updated = reader.approve_variant(root, &other)?;
    assert!(reader.approve_variant(root, &ticket).is_err());
    assert!(updated.approve_variant(root, &ticket).is_err());
    let path = root.join("story/structure.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    data["variants"][&bridge]["prose"]["flag"] = "changed".into();
    fs::write(path, serde_json::to_vec(&data)?)?;
    assert!(base.rendered(&Reader::load(root)?).is_err());
    Ok(())
}

#[test]
fn passage_diagnostics_distinguish_prose_only_state_and_incomplete_exploration() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let (book, start, bridge) = book(root)?;
    let reader = Reader::load(root)?;
    let mut plain = reader.route().unwrap();
    take(&reader, &mut plain, "Leave the key");
    plain.save(root, "ordinary")?;
    let mut keyed = reader.route().unwrap();
    take(&reader, &mut keyed, "Take the key");
    let ticket = reader.preview_variant(
        root,
        &keyed,
        "ordinary",
        ProseVariant {
            flag: "key".into(),
            markdown: ALTERNATE.into(),
        },
    )?;
    reader.approve_variant(root, &ticket)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    let report = |g: &StoryStructure| g.diagnostics(&book).join("\n");
    assert!(report(&graph).is_empty());
    graph.choices.get_mut(&start).unwrap().reverse();
    assert!(report(&graph).is_empty());
    graph.remove_choice(&start, "Take the key")?;
    let text = report(&graph);
    assert!(
        text.contains("Alternate passage unreachable") && text.contains("→ Leave the key"),
        "{text}"
    );
    let back = &mut graph.choices.get_mut(&bridge).unwrap()[0].rules;
    back.remove.clear();
    back.grant.insert("key".into());
    assert!(report(&graph).is_empty());
    graph.discoveries.insert(bridge, ["key".into()].into());
    assert!(report(&graph).contains("Original passage unreachable"));
    for i in 0..17 {
        graph.add_choice(&start, format!("Pick {i}"), &start)?;
        let choice = graph.choices.get_mut(&start).unwrap().last_mut().unwrap();
        choice.rules.grant.insert(format!("unused{i}"));
        choice.rules.forbids.insert(format!("unused{i}"));
    }
    let partial = report(&graph);
    assert!(
        partial.contains("analysis incomplete") && !partial.contains("passage unreachable"),
        "{partial}"
    );
    Ok(())
}

#[test]
fn conditional_approval_is_project_local_and_expires_when_route_rules_change() -> Result<()> {
    let projects = [tempfile::tempdir()?, tempfile::tempdir()?];
    let root = projects[0].path();
    let other = projects[1].path();
    for project in [root, other] {
        book(project)?;
        let reader = Reader::load(project)?;
        let mut plain = reader.route().unwrap();
        take(&reader, &mut plain, "Leave the key");
        plain.save(project, "ordinary")?;
    }
    let reader = Reader::load(root)?;
    let mut keyed = reader.route().unwrap();
    take(&reader, &mut keyed, "Take the key");
    let draft = ProseVariant {
        flag: "key".into(),
        markdown: ALTERNATE.into(),
    };
    let ticket = reader.preview_variant(root, &keyed, "ordinary", draft.clone())?;
    let path = other.join("story/structure.json");
    let original = fs::read(&path)?;
    assert!(
        Reader::load(other)?
            .approve_variant(other, &ticket)
            .is_err()
    );
    assert_eq!(fs::read(&path)?, original);
    reader.approve_variant(root, &ticket)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    let entry = graph.entry.clone().unwrap();
    graph.choices.get_mut(&entry).unwrap().reverse();
    graph.save(root)?;
    assert_eq!(
        keyed.rendered(&Reader::load(root)?)?.last(),
        Some(&ALTERNATE)
    );
    graph.add_choice(&entry, "Get a spare key", keyed.current())?;
    graph
        .choices
        .get_mut(&entry)
        .unwrap()
        .last_mut()
        .unwrap()
        .rules
        .grant
        .insert("key".into());
    graph.save(root)?;
    let stale = Reader::load(root)?;
    assert!(keyed.rendered(&stale).is_err());
    assert!(export_route_markdown(root, &keyed, &root.join("stale.md")).is_err());
    assert!(export_interactive_html(root, "bridge", &root.join("stale.html")).is_err());
    assert!(export_reader_package(root, "bridge", &root.join("stale")).is_err());
    let ticket = stale.preview_variant(root, &keyed, "ordinary", draft)?;
    stale.approve_variant(root, &ticket)?;
    export_interactive_html(root, "bridge", &root.join("approved.html"))?;
    Ok(())
}

#[test]
fn stale_arrival_never_falls_back_to_unearned_prose_or_items() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let (_, start, _) = book(root)?;
    let mut graph = StoryStructure::load(root)?.unwrap();
    graph
        .inventory_items
        .insert("key".into(), "Brass key".into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    take(&reader, &mut route, "Take the key");
    assert_eq!(
        reader.route_page_with_inventory(&route).1?["key"],
        "Brass key"
    );
    graph.choices.get_mut(&start).unwrap()[0].label = "Borrow the key".into();
    graph.save(root)?;
    let (page, held) = Reader::load(root)?.route_page_with_inventory(&route);
    assert!(held.is_err());
    let ReaderPage::Scene {
        markdown, choices, ..
    } = page
    else {
        panic!("expected the scene with replay guidance")
    };
    assert!(choices.is_empty());
    assert!(markdown.contains("Restart preview"));
    assert!(!markdown.contains(BASE));
    Ok(())
}

#[test]
fn motifs_follow_rendered_visits_and_repeat_only_on_the_matching_policy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, _, _) = book(root)?;
    // Keep the key through the return so First revisits the same rendered
    // passage. Last still takes the unkeyed route.
    let mut graph = StoryStructure::load(root)?.unwrap();
    let returning = graph
        .choices
        .values_mut()
        .flatten()
        .find(|c| c.label == "Return")
        .unwrap();
    returning.rules.remove.clear();
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    take(&reader, &mut base, "Leave the key");
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    take(&reader, &mut keyed, "Take the key");
    let ticket = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: ALTERNATE.into(),
        },
    )?;
    let reader = reader.approve_variant(root, &ticket)?;
    let first = reader.playtest(root, PlayPolicy::First, 12)?;
    let lit = first.motifs("lights on")?;
    assert!(!lit.truncated);
    assert_eq!(
        lit.hits.iter().map(|hit| hit.visit).collect::<Vec<_>>(),
        [2, 4]
    );
    assert!(first.motifs("empty")?.hits.is_empty());
    let last = reader.playtest(root, PlayPolicy::Last, 12)?;
    assert!(last.motifs("lights on")?.hits.is_empty());
    assert_eq!(
        last.motifs("empty")?
            .hits
            .iter()
            .map(|hit| hit.visit)
            .collect::<Vec<_>>(),
        [2]
    );
    Ok(())
}
