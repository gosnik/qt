use anyhow::Result;
use qt_novel::{Book, PassageContract, Reader, StoryStructure};
use std::{collections::BTreeSet, fs, path::Path};

fn book(root: &Path, count: usize) -> Result<Book> {
    let mut book = Book::create(root, "Arrival audit")?;
    for index in 1..count {
        book.add_scene(root, &format!("Scene {index}"))?;
    }
    for (index, scene) in book.scenes.iter().enumerate() {
        fs::write(root.join(scene.path()), format!("Passage {index}.\n"))?;
    }
    Ok(book)
}

#[test]
fn audit_finds_unsampled_middle_arrival_before_discovery_and_names_item() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut book = book(root, 2)?;
    book.scenes[0].day = 8;
    book.scenes[1].day = 2;
    book.save(root)?;
    let start = &book.scenes[0].id;
    let merge = &book.scenes[1].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    for label in ["First", "Middle", "Last"] {
        graph.add_choice(start, label, merge)?;
    }
    for slot in [0, 2] {
        graph.choices.get_mut(start).unwrap()[slot]
            .rules
            .grant
            .insert("key".into());
    }
    graph
        .discoveries
        .insert(merge.clone(), BTreeSet::from(["key".into()]));
    graph
        .inventory_items
        .insert("key".into(), "Brass key".into());
    graph.toggle_ending(merge)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[start][1]);
    let pin = reader.passage_contract(root, &route)?.pin();
    reader.save_passage_contract(
        root,
        &route,
        &pin,
        Some(PassageContract {
            requires: BTreeSet::from(["key".into()]),
            ..Default::default()
        }),
    )?;
    let report = reader.play_report(root, 8)?;
    assert!(
        report.audit.incomplete.is_none(),
        "{:?}",
        report.audit.incomplete
    );
    assert!(
        report.audit.checked >= 2,
        "distinct entry states must survive a merged post-arrival state"
    );
    let missed = report
        .audit
        .findings
        .iter()
        .find(|finding| {
            finding.scene == *merge
                && finding.witness.contains("Middle")
                && finding.concerns.iter().any(|s| s.contains("key"))
        })
        .expect("middle path missing the entry key must be witnessed");
    assert!(
        missed
            .concerns
            .iter()
            .any(|s| s.contains("Brass key") && s.contains("key"))
    );
    assert_eq!(missed.flashback, Some((8, 2)));
    assert!(!missed.alternate);
    assert_eq!(report.audit.omitted, 0);
    Ok(())
}

#[test]
fn audit_terminates_on_loop_and_linear_book_has_complete_coverage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = book(root, 2)?;
    let reader = Reader::load(root)?;
    let linear = reader.play_report(root, 8)?;
    assert!(linear.audit.incomplete.is_none());
    assert!(linear.audit.checked >= 2);
    assert!(linear.audit.findings.is_empty());
    let mut graph = StoryStructure::default();
    let first = &book.scenes[0].id;
    let second = &book.scenes[1].id;
    graph.set_entry(first);
    graph.add_choice(first, "Loop", first)?;
    graph.add_choice(first, "Finish", second)?;
    graph.toggle_ending(second)?;
    graph.save(root)?;
    let report = Reader::load(root)?.play_report(root, 8)?;
    assert!(report.audit.incomplete.is_none());
    assert!(report.audit.checked >= 2);
    assert_eq!(report.audit.omitted, 0);
    Ok(())
}

#[test]
fn audit_reports_missing_scene_and_stale_saved_prose_as_incomplete_or_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = book(root, 2)?;
    let mut graph = StoryStructure::default();
    graph.set_entry(&book.scenes[0].id);
    graph.add_choice(&book.scenes[0].id, "Lost", "missing-scene")?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let report = reader.play_report(root, 8)?;
    assert!(report.audit.incomplete.is_some());
    assert!(report.audit.findings.iter().all(|f| !f.witness.is_empty()));
    fs::write(root.join(book.scenes[0].path()), "Changed after loading")?;
    assert!(reader.play_report(root, 8).is_err());
    Ok(())
}

#[test]
fn audit_marks_exponential_search_incomplete_without_claiming_full_coverage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = book(root, 2)?;
    let first = &book.scenes[0].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(first);
    for n in 0..17 {
        let flag = format!("flag{n}");
        graph.add_choice(first, format!("Gain {n}"), first)?;
        let choice = graph.choices.get_mut(first).unwrap().last_mut().unwrap();
        choice.rules.forbids.insert(flag.clone());
        choice.rules.grant.insert(flag);
    }
    graph.save(root)?;
    let report = Reader::load(root)?.play_report(root, 2)?;
    assert!(
        report.audit.incomplete.is_some(),
        "bounded exploration must not claim full coverage"
    );
    assert!(report.audit.findings.iter().all(|f| !f.witness.is_empty()));
    Ok(())
}
