//! Knowledge comparison must preserve path history without exposing witnesses
//! in ordinary viewpoint projections.
use anyhow::Result;
use qt_novel::{Book, FactReveals, Reader, RouteFact, Scene, StoryStructure, Viewpoint};
use serde_json::Value;
use std::{fs, path::Path};

fn fixture(root: &Path) -> Result<Reader> {
    let mut book = Book::create(root, "Knowledge bounds")?;
    book.scenes.clear();
    for id in ["start", "left", "right", "merge"] {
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
    graph
        .discoveries
        .insert("start".into(), ["signal".into()].into());
    for (from, label, to) in [
        ("start", "Left", "left"),
        ("start", "Right", "right"),
        ("left", "Merge", "merge"),
        ("right", "Merge", "merge"),
        ("merge", "Loop", "left"),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph.save(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"schema":1,"entities":[{"id":"mara","name":"Mara","kind":"character"}],"relationships":[],"notes":[]}"#,
    )?;
    Reader::load(root)
}

fn route(reader: &Reader, labels: &[&str]) -> qt_novel::ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        let qt_novel::ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
            panic!("expected scene");
        };
        route.follow(choices.iter().find(|c| c.label == *label).unwrap());
    }
    route
}

fn approve(reader: &Reader, root: &Path) -> Result<()> {
    let source = route(reader, &["Left"]);
    let preview = reader.preview_fact_with_reveals(
        root,
        &source,
        RouteFact {
            flag: "signal".into(),
            absent: false,
            subject: "Beacon".into(),
            claim: "the beacon flashes amber".into(),
            reader: true,
            known_by: "@mara".into(),
        },
        FactReveals {
            reader: Some("merge".into()),
            characters: Some("merge".into()),
        },
    )?;
    reader.approve_fact(root, &preview)
}

#[test]
fn equal_state_merge_and_loop_have_private_known_and_unknown_witnesses() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let reader = fixture(root)?;
    approve(&reader, root)?;
    let right = route(&reader, &["Right", "Merge"]);
    let left = route(&reader, &["Left", "Merge"]);
    let looped = route(&reader, &["Right", "Merge", "Loop", "Merge"]);
    for who in [Viewpoint::Reader, Viewpoint::Character("@mara".into())] {
        assert!(
            !right
                .viewpoint(root, &who)?
                .contains("the beacon flashes amber")
        );
        assert!(
            left.viewpoint(root, &who)?
                .contains("the beacon flashes amber")
        );
        assert!(
            looped
                .viewpoint(root, &who)?
                .contains("the beacon flashes amber")
        );
        let report = right.compare(root, &who)?;
        let mut lines = report.lines();
        let line = lines
            .find(|line| line.contains("the beacon flashes amber"))
            .unwrap();
        assert!(line.contains("Sometimes"), "{report}");
        let known = lines.next().expect("known witness");
        let unknown = lines.next().expect("unknown witness");
        assert!(known.trim_start().starts_with("known:"), "{report}");
        assert!(unknown.trim_start().starts_with("unknown:"), "{report}");
        assert!(
            known.contains("start") && known.contains("left") && known.contains("merge"),
            "{line}"
        );
        assert!(
            unknown.contains("start") && unknown.contains("right") && unknown.contains("merge"),
            "{line}"
        );
        let visible = left.viewpoint(root, &who)?;
        assert!(
            !visible.contains("known:") && !visible.contains("unknown:") && !visible.contains("—#"),
            "{visible}"
        );
    }
    Ok(())
}

#[test]
fn excessive_notebook_entries_report_incomplete() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let reader = fixture(root)?;
    approve(&reader, root)?;
    let file = root.join("story/notes.json");
    let mut notes: Value = serde_json::from_slice(&fs::read(&file)?)?;
    let template = notes["notes"][0].clone();
    notes["notes"] = Value::Array((0..4097).map(|_| template.clone()).collect());
    fs::write(file, serde_json::to_vec(&notes)?)?;
    let error = route(&reader, &["Right", "Merge"])
        .compare(root, &Viewpoint::Reader)
        .expect_err("oversized knowledge comparison must not claim complete coverage");
    let message = format!("{error:#}").to_lowercase();
    assert!(
        message.contains("incomplete") || message.contains("limit"),
        "{message}"
    );
    Ok(())
}
