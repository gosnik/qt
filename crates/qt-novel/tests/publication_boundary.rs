use anyhow::Result;
use qt_novel::{
    Book, PassageContract, ProseVariant, Reader, StoryStructure, ThreadAction, ThreadPlan,
    export_interactive_html, export_reader_package, export_route_markdown,
};
use std::{fs, path::Path};

fn files(root: &Path) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            result.extend(files(&path)?);
        } else {
            result.push(fs::read_to_string(path)?);
        }
    }
    Ok(result)
}

#[path = "support/offline.rs"]
mod offline;

#[test]
fn publication_projects_only_reader_safe_branch_content() -> Result<()> {
    harbor(false)
}

#[test]
#[ignore = "requires QT_NOVEL_BROWSER pointing to Chrome or Chromium"]
fn harbor_browser_matches_both_published_routes() -> Result<()> {
    harbor(true)
}

fn harbor(browser: bool) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut book = Book::create(root, "Harbor")?;
    for title in ["Search", "Walk", "Gate"] {
        book.add_scene(root, title)?;
    }
    let [start, search, walk, gate] = std::array::from_fn(|i| book.scenes[i].id.clone());
    for (scene, prose) in book.scenes.iter().zip([
        "At the harbor.",
        "Search the shed.",
        "Walk the road.",
        "The gate opens.",
    ]) {
        fs::write(root.join(scene.path()), prose)?;
    }
    book.scenes[3].summary = "PRIVATE scene synopsis".into();
    book.scenes[3].pov = "PRIVATE narrator".into();
    book.save(root)?;
    // Preserve a genuine approved linear decision when branching is added.
    use qt_novel::story_ledger::{self, Audience, Change, Status};
    let staged = story_ledger::open(root, &book)?.stage(
        root,
        &book,
        Change {
            scene: start.clone(),
            day: 0,
            span: [0, 14],
            revision: qt_novel::writer_profile::digest("At the harbor."),
            property: "Harbor".into(),
            value: "PRIVATE ledger".into(),
            audience: Audience::World,
            reveal: start.clone(),
        },
        "At the harbor.",
    )?;
    staged.decide(root, &book, staged.revision(), Status::Approved)?;
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Search", &search)?;
    graph.add_choice(&start, "Walk", &walk)?;
    graph.add_choice(&search, "Enter", &gate)?;
    graph.add_choice(&walk, "Enter", &gate)?;
    graph.choices.get_mut(&start).unwrap()[0]
        .rules
        .grant
        .insert("key".into());
    graph.choices.get_mut(&search).unwrap()[0]
        .rules
        .relationships
        .insert("Mara>Jo".into(), "trust".into());
    graph.choices.get_mut(&search).unwrap()[0]
        .requires
        .insert("key".into());
    graph.toggle_ending(&gate)?;
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"schema":1,"notes":[{"id":"secret","kind":"fact","claim":"PRIVATE notebook","state":"approved","sources":[{"scene":"scene-001"}]}],"entities":[],"relationships":[]}"#,
    )?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    base.follow(&graph.choices[&start][1]);
    base.follow(&graph.choices[&walk][0]);
    base.save(root, "walk")?;
    let mut keyed = reader.route().unwrap();
    keyed.follow(&graph.choices[&start][0]);
    keyed.follow(&graph.choices[&search][0]);
    let variant = reader.preview_variant(
        root,
        &keyed,
        "walk",
        ProseVariant {
            flag: "key".into(),
            markdown: "The key opens the gate.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &variant)?;
    let board = reader.passage_contract(root, &keyed)?;
    reader.save_passage_contract(
        root,
        &keyed,
        &board.pin(),
        Some(PassageContract {
            objective: "PRIVATE guidance".into(),
            ..Default::default()
        }),
    )?;
    qt_novel::writer_profile::save(
        root,
        None,
        qt_novel::writer_profile::Profile {
            preserve: "PRIVATE style".into(),
            ..Default::default()
        },
    )?;
    let board = reader.story_threads(root, &keyed)?;
    reader.save_thread(
        root,
        &keyed,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "PRIVATE thread".into(),
            ..Default::default()
        }),
    )?;
    fs::write(root.join("style.md"), "PRIVATE rules")?;
    fs::write(root.join(".qt/novelist/review.json"), "PRIVATE review")?;

    let output = tempfile::tempdir()?;
    let out = output.path();
    let twee = out.join("harbor.twee");
    let error = qt_novel::export_twee(root, &start, &twee).unwrap_err();
    let message = format!("{error:#}");
    for expected in [
        "grant",
        "relationship",
        "conditional prose",
        "Offline reader",
        &gate,
    ] {
        assert!(message.contains(expected), "{message}");
    }
    assert!(!twee.exists());
    export_reader_package(root, &start, &out.join("reader"))?;
    export_interactive_html(root, &start, &out.join("book.html"))?;
    export_route_markdown(root, &keyed, &out.join("route.md"))?;
    export_route_markdown(root, &base, &out.join("walk.md"))?;
    let walk_md = fs::read_to_string(out.join("walk.md"))?;
    assert!(walk_md.contains("Walk the road.") && walk_md.contains("The gate opens."));
    assert!(!walk_md.contains("PRIVATE") && !walk_md.contains("The key opens the gate."));
    let loaded = qt_novel::load_reader_package(&out.join("reader"))?;
    assert!(loaded.choices[&start][0].rules.grant.contains("key"));
    assert!(loaded.choices[&search][0].requires.contains("key"));
    assert_eq!(
        loaded.choices[&search][0].rules.relationships["Mara>Jo"],
        "trust"
    );
    let package = files(&out.join("reader"))?.join("\n");
    let html = fs::read_to_string(out.join("book.html"))?;
    let route = fs::read_to_string(out.join("route.md"))?;
    for public in [&package, &html, &route] {
        assert!(!public.contains("PRIVATE"), "{public}");
        assert!(public.contains("The key opens the gate."));
        assert!(public.contains("At the harbor."));
    }
    for public in [&package, &html] {
        assert!(public.contains("The gate opens."));
        assert!(public.contains("key"));
        assert!(public.contains("trust"));
    }
    assert!(html.contains(r#"data-grant="key""#));
    assert!(html.contains(r#"data-requires="key""#));
    assert!(html.contains(r#"data-variant="key""#));
    assert!(!route.contains("Walk the road.") && !route.contains("The gate opens."));
    // Compare complete, ordered passage bodies, including the approved variant.
    for (path, markdown) in [(&keyed, &route), (&base, &walk_md)] {
        let bodies = markdown
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect::<Vec<_>>();
        assert_eq!(bodies, path.rendered(&reader)?);
    }
    if browser {
        offline::replay(
            root,
            &reader,
            &html,
            &[
                "restart", "Search", "Enter", "back", "back", "Walk", "Enter", "restart",
            ],
        )?;
    }
    Ok(())
}

#[test]
fn twee_import_reports_untranslated_guards_and_state_effects() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("harbor.twee");
    fs::write(
        &source,
        r#":: StoryTitle
Harbor

:: StoryData
{"start":"Harbor"}

:: Harbor
At the harbor.
[[Search|Search]]
[[Walk|Walk]]

:: Search
<<set $key = true>>
<<if $key>>[[Enter|Gate]]<</if>>

:: Walk
[[Enter|Gate]]

:: Gate
The gate opens."#,
    )?;
    let dest = tmp.path().join("import");
    let (book, warnings) = qt_novel::import_twine(&source, &dest)?;
    let report = fs::read_to_string(dest.join("research/import-report.md"))?;
    let warning = warnings
        .iter()
        .find(|w| w.contains("`Search`"))
        .expect("passage warning");
    assert!(
        warning.contains("unconditionally")
            && warning.contains("assignments")
            && warning.contains("Branches")
    );
    assert!(report.contains(warning));
    let graph = StoryStructure::load(&dest)?.unwrap();
    let choice = &graph.choices[&book.scenes[1].id][0];
    assert_eq!(choice.to, book.scenes[3].id);
    assert!(choice.requires.is_empty() && choice.rules.grant.is_empty());
    Ok(())
}

#[test]
fn static_twee_roundtrips_without_private_data_or_overwriting() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut book = Book::create(root, "Harbor")?;
    for title in ["Arrival", "Home"] {
        book.add_scene(root, title)?;
    }
    let [home, arrival, end] = std::array::from_fn(|i| book.scenes[i].id.clone());
    book.scenes[0].title = "Harbor".into();
    book.scenes[0].summary = "PRIVATE summary".into();
    book.save(root)?;
    for (scene, prose) in
        book.scenes
            .iter()
            .zip(["A quiet home.", "\nA busy harbor.\n\n", "The journey ends."])
    {
        fs::write(root.join(scene.path()), prose)?;
    }
    let mut graph = StoryStructure::default();
    graph.set_entry(&arrival);
    graph.add_choice(&arrival, "Go home", &home)?;
    graph.add_choice(&home, "Return", &arrival)?;
    graph.add_choice(&home, "Rest", &end)?;
    graph.toggle_ending(&end)?;
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"schema":1,"notes":[{"claim":"PRIVATE notebook"}]}"#,
    )?;
    qt_novel::writer_profile::save(
        root,
        None,
        qt_novel::writer_profile::Profile {
            preserve: "PRIVATE style".into(),
            ..Default::default()
        },
    )?;
    let output = root.join("harbor.twee");
    qt_novel::export_twee(root, "harbor", &output)?;
    let text = fs::read_to_string(&output)?;
    assert!(!text.contains("PRIVATE"));
    assert!(text.contains("A busy harbor.") && text.contains("A quiet home."));
    assert!(qt_novel::export_twee(root, "harbor", &output).is_err());
    assert_eq!(fs::read_to_string(&output)?, text);
    let dest = root.join("imported");
    let (imported, warnings) = qt_novel::import_twine(&output, &dest)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let graph = StoryStructure::load(&dest)?.unwrap();
    let find = |title: &str| imported.scenes.iter().find(|s| s.title == title).unwrap();
    let arrival = find("Arrival");
    let home = find("Harbor");
    let end = find("Home");
    assert_eq!(graph.entry.as_ref(), Some(&arrival.id));
    assert!(
        graph.choices[&arrival.id]
            .iter()
            .any(|c| c.to == home.id && c.label == "Go home")
    );
    assert!(
        graph.choices[&home.id]
            .iter()
            .any(|c| c.to == arrival.id && c.label == "Return")
    );
    assert!(graph.endings.contains(&end.id));
    // The source retains authored boundary lines. QT import normalizes them.
    assert!(text.contains(":: Arrival\n\nA busy harbor.\n\n"));
    assert_eq!(
        fs::read_to_string(dest.join(arrival.path()))?,
        "A busy harbor.\n"
    );
    for title in [
        "PassageHeader",
        "StoryMenu",
        "StoryData",
        "Harbor",
        "Bad[title]",
    ] {
        book.scenes[1].title = title.into();
        book.save(root)?;
        let rejected = root.join("bad-title.twee");
        assert!(qt_novel::export_twee(root, "harbor", &rejected).is_err());
        assert!(!rejected.exists());
    }
    book.scenes[1].title = "Arrival".into();
    book.save(root)?;
    for syntax in [":: Injected", "[[Injected]]", "<<set $x = 1>>"] {
        fs::write(root.join(book.scenes[0].path()), syntax)?;
        let rejected = root.join("rejected.twee");
        assert!(
            qt_novel::export_twee(root, "harbor", &rejected).is_err(),
            "{syntax}"
        );
        assert!(!rejected.exists());
    }
    Ok(())
}

#[test]
fn twee_preflight_reports_each_guard_and_effect_before_writing() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut book = Book::create(root, "Arrival")?;
    book.add_scene(root, "Bay")?;
    let start = &book.scenes[0].id;
    let end = &book.scenes[1].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    graph.toggle_ending(end)?;
    graph.add_choice(start, "Depart", end)?;
    graph
        .discoveries
        .entry(start.clone())
        .or_default()
        .insert("key".into());
    let choice = &mut graph.choices.get_mut(start).unwrap()[0];
    choice.requires.insert("key".into());
    choice.rules.forbids.insert("storm".into());
    choice.rules.remove.insert("key".into());
    choice.rules.grant.insert("pass".into());
    choice
        .rules
        .requires_relationships
        .insert("Kit>Jo".into(), String::new());
    choice
        .rules
        .relationships
        .insert("Kit>Jo".into(), "trust".into());
    graph.save(root)?;
    let path = root.join("arrival.twee");
    let message = qt_novel::export_twee(root, "arrival", &path)
        .unwrap_err()
        .to_string();
    for issue in [
        "discoveries",
        "choice 1",
        "required flag",
        "forbidden flag",
        "remove",
        "grant",
        "relationship guard",
        "relationship change",
        "Offline reader",
    ] {
        assert!(message.contains(issue), "{message}");
    }
    assert!(!path.exists());
    Ok(())
}
