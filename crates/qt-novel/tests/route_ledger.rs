use anyhow::Result;
use qt_novel::{
    Book, Choice, ProseVariant, Reader, ReaderPage, ReadingRoute, StoryStructure, Viewpoint,
    story_ledger::{self as ledger, Audience, Change, DecisionRef, Status},
    writer_profile::digest,
};
use std::{collections::BTreeMap, fs, path::Path};

fn fixture(root: &Path) -> Result<(Book, StoryStructure, BTreeMap<String, DecisionRef>)> {
    let mut book = Book::create(root, "Crossing")?;
    book.scenes.clear();
    for (i, id) in ["start", "left", "right", "merge", "end"]
        .into_iter()
        .enumerate()
    {
        book.scenes.push(qt_novel::Scene {
            id: id.into(),
            title: id.into(),
            day: i as i32 + 1,
            ..Default::default()
        });
        fs::write(
            root.join(format!("manuscript/{id}.md")),
            format!("Evidence from {id}."),
        )?;
    }
    book.save(root)?;
    let mut review = ledger::open(root, &book)?;
    for (source, reveal, property, value, audience) in [
        (0, 3, "Weather", "Rain", Audience::Reader),
        (1, 3, "Left witness", "Saw the lantern", Audience::Reader),
        (2, 3, "Right witness", "Heard the bell", Audience::Reader),
        (1, 4, "Late detail", "The seal broke", Audience::Reader),
        (3, 3, "Later storm", "Thunder", Audience::Reader),
        (0, 0, "Private plan", "AUTHOR-ONLY", Audience::Author),
        (0, 0, "World plan", "WORLD-ONLY", Audience::World),
        (
            0,
            0,
            "Character plan",
            "CHARACTER-ONLY",
            Audience::Character("Mara".into()),
        ),
        (
            0,
            0,
            "Narrator plan",
            "NARRATOR-ONLY",
            Audience::Narrator("Kit".into()),
        ),
    ] {
        let scene = &book.scenes[source];
        let text = scene.read(root)?;
        let change = Change {
            property: property.into(),
            value: value.into(),
            day: scene.day,
            audience,
            scene: scene.id.clone(),
            span: [0, 8],
            revision: digest(&text),
            reveal: book.scenes[reveal].id.clone(),
        };
        review = review.stage(root, &book, change, "Evidence")?;
        review = review.decide(root, &book, review.revision(), Status::Approved)?;
    }
    let refs = ledger::Decisions::load(root, &book)?
        .choices()
        .map(|d| (d.property.clone(), d.reference.clone()))
        .collect();
    let mut graph = StoryStructure::default();
    graph.set_entry("start");
    for (from, label, to) in [
        ("start", "Left", "left"),
        ("start", "Right", "right"),
        ("start", "Skip", "merge"),
        ("left", "Merge", "merge"),
        ("right", "Merge", "merge"),
        ("merge", "Loop", "left"),
        ("merge", "Finish", "end"),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph.toggle_ending("end")?;
    graph.save(root)?;
    Ok((book, graph, refs))
}

fn route(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
            panic!("expected a scene");
        };
        let choice: Choice = choices.into_iter().find(|c| c.label == *label).unwrap();
        route.follow(&choice);
    }
    route
}

#[test]
fn ledger_comparison_is_path_scoped_and_delayed_until_a_later_reveal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, _, refs) = fixture(root)?;
    let reader = Reader::load(root)?;
    let right = route(&reader, &["Right", "Merge"]);
    right.save(root, "right")?;
    // The first merge precedes the left witness. Only the second merge can
    // reveal that witness, even though the same scene appears twice.
    let left = route(&reader, &["Skip", "Loop", "Merge"]);
    let plain = reader.convergence(root, &left, "right", &Viewpoint::Reader)?;
    assert!(plain.ledger.is_none());
    let comparison = reader.convergence_with_ledger(root, &left, "right")?;
    let [current, saved] = comparison.ledger.as_ref().unwrap();
    let find = |items: &[qt_novel::story_ledger::RouteDecision], property: &str| {
        items
            .iter()
            .find(|item| item.property == property)
            .map(|item| {
                (
                    item.reference.clone(),
                    item.value.clone(),
                    item.day,
                    item.source_visit,
                    item.reveal_visit,
                )
            })
    };
    assert_eq!(
        find(current, "Weather"),
        Some((refs["Weather"].clone(), "Rain".into(), 1, 1, 2))
    );
    assert_eq!(
        find(current, "Left witness"),
        Some((
            refs["Left witness"].clone(),
            "Saw the lantern".into(),
            2,
            3,
            4
        ))
    );
    assert!(find(current, "Right witness").is_none());
    assert!(find(current, "Late detail").is_none());
    assert_eq!(
        find(saved, "Right witness"),
        Some((
            refs["Right witness"].clone(),
            "Heard the bell".into(),
            3,
            2,
            3
        ))
    );
    assert!(find(saved, "Left witness").is_none());
    assert!(find(saved, "Private plan").is_none() && find(current, "Private plan").is_none());
    for property in ["World plan", "Character plan", "Narrator plan"] {
        assert!(find(saved, property).is_none() && find(current, property).is_none());
    }
    Ok(())
}

#[test]
fn flashback_to_earlier_day_does_not_carry_later_chronology() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fixture(root)?;
    let reader = Reader::load(root)?;
    let merge = route(&reader, &["Skip"]);
    merge.save(root, "later")?;
    let other_merge = route(&reader, &["Left", "Merge"]);
    let compared = reader.convergence_with_ledger(root, &other_merge, "later")?;
    let [current, saved] = compared.ledger.as_ref().unwrap();
    assert!(
        current
            .iter()
            .any(|d| d.property == "Later storm" && d.day == 4)
    );
    assert!(
        saved
            .iter()
            .any(|d| d.property == "Later storm" && d.day == 4)
    );

    // Both routes end at left on day 2. The flashback has actually visited
    // merge on day 4, but its later claim must not appear in this projection.
    let direct = route(&reader, &["Left"]);
    direct.save(root, "direct")?;
    let flashback = route(&reader, &["Skip", "Loop"]);
    let compared = reader.convergence_with_ledger(root, &flashback, "direct")?;
    let [current, saved] = compared.ledger.as_ref().unwrap();
    assert!(
        current
            .iter()
            .chain(saved)
            .all(|d| d.property != "Later storm")
    );
    assert!(
        current
            .iter()
            .any(|d| d.property == "Weather" && d.reveal_visit == 2)
    );
    assert!(saved.iter().all(|d| d.property != "Weather"));
    Ok(())
}

#[test]
fn alternate_prose_cannot_supply_base_source_or_reveal_evidence() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, mut graph, _) = fixture(root)?;
    graph.choices.get_mut("start").unwrap()[0]
        .rules
        .grant
        .insert("key".into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let keyed_left = route(&reader, &["Left"]);
    route(&reader, &["Skip", "Loop"]).save(root, "base-left")?;
    let ticket = reader.preview_variant(
        root,
        &keyed_left,
        "base-left",
        ProseVariant {
            flag: "key".into(),
            markdown: "Alternate left passage.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &ticket)?;
    let keyed_merge = route(&reader, &["Left", "Merge"]);
    let base_merge = route(&reader, &["Skip"]);
    base_merge.save(root, "base-merge")?;
    let compared = reader.convergence_with_ledger(root, &keyed_merge, "base-merge")?;
    let [current, saved] = compared.ledger.as_ref().unwrap();
    assert!(current.iter().all(|d| d.property != "Left witness"));
    assert!(current.iter().any(|d| d.property == "Weather"));
    assert!(saved.iter().any(|d| d.property == "Weather"));

    let ticket = reader.preview_variant(
        root,
        &keyed_merge,
        "base-merge",
        ProseVariant {
            flag: "key".into(),
            markdown: "Alternate merge passage.".into(),
        },
    )?;
    let reader = reader.approve_variant(root, &ticket)?;
    let keyed_merge = route(&reader, &["Left", "Merge"]);
    let compared = reader.convergence_with_ledger(root, &keyed_merge, "base-merge")?;
    let [current, saved] = compared.ledger.as_ref().unwrap();
    assert!(
        current
            .iter()
            .all(|d| d.property != "Weather" && d.property != "Later storm")
    );
    assert!(saved.iter().any(|d| d.property == "Weather"));
    assert!(saved.iter().any(|d| d.property == "Later storm"));
    Ok(())
}

#[test]
fn ledger_comparison_fails_closed_on_changed_evidence_and_preserves_plain_comparison() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fixture(root)?;
    let reader = Reader::load(root)?;
    let right = route(&reader, &["Right", "Merge"]);
    right.save(root, "right")?;
    let left = route(&reader, &["Left", "Merge"]);
    let ledger_path = root.join(ledger::FILE);
    let before = fs::read(&ledger_path)?;
    let source = root.join("manuscript/left.md");
    let prose = fs::read(&source)?;
    fs::write(&source, "Changed evidence")?;
    assert!(
        reader
            .convergence_with_ledger(root, &left, "right")
            .is_err()
    );
    fs::write(source, prose)?;
    assert_eq!(fs::read(&ledger_path)?, before);
    fs::write(&ledger_path, b"{invalid")?;
    assert!(
        reader
            .convergence_with_ledger(root, &left, "right")
            .is_err()
    );
    assert!(
        reader
            .convergence(root, &left, "right", &Viewpoint::Reader)?
            .ledger
            .is_none()
    );
    Ok(())
}
