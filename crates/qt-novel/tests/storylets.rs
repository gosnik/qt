#[path = "support/offline.rs"]
mod offline;

use anyhow::Result;
use qt_novel::{
    Book, Choice, Reader, ReaderPage, ReadingRoute, StoryStructure, Storylet,
    export_interactive_html, export_twee,
};
use serde_json::json;
use std::{fs, path::Path};

fn fixture(root: &Path) -> Result<(Book, StoryStructure, Storylet)> {
    let mut book = Book::create(root, "Storylet hubs")?;
    book.scenes.clear();
    for id in ["first", "second", "storylet", "end"] {
        book.scenes.push(qt_novel::Scene {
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
    graph.set_entry("first");
    graph
        .discoveries
        .insert("first".into(), ["key".into()].into());
    for (from, label, to) in [
        ("first", "Continue", "second"),
        ("second", "Drop key", "second"),
        ("second", "Finish", "end"),
        ("storylet", "Return", "second"),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph.choices.get_mut("second").unwrap()[0]
        .rules
        .remove
        .insert("key".into());
    graph.choices.get_mut("first").unwrap()[0]
        .extra
        .insert("future".into(), json!({"keep":true}));
    graph.toggle_ending("end")?;
    let storylet = Storylet {
        sources: ["first".into(), "second".into()].into(),
        target: "storylet".into(),
        label: "Visit".into(),
        requires: Some("key".into()),
        once: true,
    };
    Ok((book, graph, storylet))
}

fn choices(reader: &Reader, route: &ReadingRoute) -> Vec<Choice> {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("expected a scene");
    };
    choices
}

fn labels(reader: &Reader, route: &ReadingRoute) -> Vec<String> {
    choices(reader, route)
        .into_iter()
        .map(|c| c.label)
        .collect()
}

fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    route.follow(
        &choices(reader, route)
            .into_iter()
            .find(|c| c.label == label)
            .unwrap_or_else(|| panic!("missing {label}")),
    );
}

#[test]
fn shared_storylet_is_guarded_once_across_hubs_and_replays() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (book, mut graph, storylet) = fixture(root)?;
    let original = graph.clone();
    graph.offer_storylet(&book, &storylet)?;
    let once = storylet.once_id();
    for source in ["first", "second"] {
        let edges = &graph.choices[source];
        let old = &original.choices[source];
        assert_eq!(&edges[..old.len()], old.as_slice());
        let visit = edges.iter().find(|c| c.label == "Visit").unwrap();
        assert_eq!(visit.to, "storylet");
        assert!(visit.requires.contains("key"));
        assert!(visit.rules.forbids.contains(&once));
        assert!(visit.rules.grant.contains(&once));
    }
    assert_eq!(graph.choices["storylet"], original.choices["storylet"]);
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    assert!(labels(&reader, &route).contains(&"Visit".into()));
    take(&reader, &mut route, "Visit");
    take(&reader, &mut route, "Return");
    assert!(!labels(&reader, &route).contains(&"Visit".into()));
    route.save(root, "visited")?;
    let (_, resumed) = Reader::resume(root, "visited")?;
    assert!(!labels(&reader, &resumed).contains(&"Visit".into()));
    route.back();
    route.back();
    assert!(labels(&reader, &route).contains(&"Visit".into()));
    take(&reader, &mut route, "Continue");
    assert!(labels(&reader, &route).contains(&"Visit".into()));
    take(&reader, &mut route, "Drop key");
    assert!(!labels(&reader, &route).contains(&"Visit".into()));
    route.back();
    take(&reader, &mut route, "Visit");
    take(&reader, &mut route, "Return");
    assert!(!labels(&reader, &route).contains(&"Visit".into()));
    let output = root.join("story.twee");
    let error = export_twee(root, "storylets", &output)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Static Twee"), "{error}");
    assert!(!output.exists());
    Ok(())
}

#[test]
#[ignore = "requires QT_NOVEL_BROWSER pointing to a headless Chromium executable"]
fn offline_storylet_matches_reader_after_visit_back_and_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (book, mut graph, storylet) = fixture(root)?;
    graph.offer_storylet(&book, &storylet)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let html = root.join("story.html");
    export_interactive_html(root, "storylets", &html)?;
    offline::replay(
        root,
        &reader,
        &fs::read_to_string(html)?,
        &[
            "Visit", "Return", "back", "restart", "Continue", "Visit", "Return", "Drop key",
            "back", "restart",
        ],
    )
}
