use anyhow::Result;
use qt_novel::{
    Book, CounterRule, PlayPolicy, PlayStop, Reader, ReaderPage, ReadingRoute, RouteEffect,
    RouteFinding, StoryStructure, Viewpoint,
};
use std::{fs, path::Path};

fn rule(min: u16, max: u16, set: Option<u16>, add: Option<i16>) -> CounterRule {
    CounterRule {
        id: "coins".into(),
        min,
        max,
        set,
        add,
    }
}

fn setup(root: &Path) -> Result<(Book, StoryStructure)> {
    let mut book = Book::create(root, "Counters")?;
    book.add_scene(root, "Ending")?;
    for scene in &book.scenes {
        fs::write(root.join(scene.path()), "A scene.\n")?;
    }
    let start = &book.scenes[0].id;
    let end = &book.scenes[1].id;
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    for (label, target, counter) in [
        ("Earn", start, rule(0, 1, None, Some(1))),
        ("Spend", end, rule(2, 2, None, Some(-2))),
        ("Empty", end, rule(0, 0, None, None)),
        ("Underflow", end, rule(0, 9999, None, Some(-1))),
        ("Fill", start, rule(0, 9999, Some(9999), None)),
        ("Overflow", end, rule(0, 9999, None, Some(1))),
    ] {
        graph.add_choice(start, label, target)?;
        graph
            .choices
            .get_mut(start)
            .unwrap()
            .last_mut()
            .unwrap()
            .rules
            .counter = Some(counter);
    }
    graph.toggle_ending(end)?;
    graph.save(root)?;
    Ok((book, graph))
}

fn labels(route: &ReadingRoute, reader: &Reader) -> Result<Vec<String>> {
    Ok(route
        .history(reader)?
        .last()
        .unwrap()
        .offered
        .iter()
        .map(|c| c.label.to_owned())
        .collect())
}

fn follow(route: &mut ReadingRoute, reader: &Reader, label: &str) {
    let ReaderPage::Scene { choices, .. } = reader.page(route.current()) else {
        panic!("scene missing")
    };
    route.follow(
        choices
            .iter()
            .find(|choice| choice.label == label)
            .expect("choice missing"),
    );
}

#[test]
fn counters_replay_guards_effects_back_resume_and_stale_pin() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, mut graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    assert!(labels(&route, &reader)?.contains(&"Empty".into()));
    assert!(!labels(&route, &reader)?.contains(&"Spend".into()));
    assert!(!labels(&route, &reader)?.contains(&"Underflow".into()));
    let mut full = reader.route().unwrap();
    follow(&mut full, &reader, "Fill");
    assert!(!labels(&full, &reader)?.contains(&"Overflow".into()));
    follow(&mut route, &reader, "Earn");
    assert!(
        route
            .history(&reader)?
            .last()
            .unwrap()
            .effects
            .contains(&RouteEffect::Counter {
                id: "coins",
                before: 0,
                after: 1
            })
    );
    follow(&mut route, &reader, "Earn");
    assert!(labels(&route, &reader)?.contains(&"Spend".into()));
    assert!(!labels(&route, &reader)?.contains(&"Earn".into()));
    route.save(root, "two")?;
    let (fresh, mut restored) = Reader::resume(root, "two")?;
    assert_eq!(restored.history(&fresh)?, route.history(&reader)?);
    restored.back();
    assert!(!labels(&restored, &fresh)?.contains(&"Spend".into()));
    assert!(labels(&restored, &fresh)?.contains(&"Earn".into()));
    follow(&mut route, &reader, "Spend");
    assert!(
        route
            .history(&reader)?
            .last()
            .unwrap()
            .effects
            .contains(&RouteEffect::Counter {
                id: "coins",
                before: 2,
                after: 0
            })
    );
    graph.choices.get_mut(&book.scenes[0].id).unwrap()[0]
        .rules
        .counter = Some(rule(0, 1, None, Some(2)));
    graph.save(root)?;
    assert!(Reader::resume(root, "two").is_err());
    Ok(())
}

#[test]
fn counter_changes_prevent_false_loop_and_numeric_search_finds_guarded_exit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (_book, _graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let walk = reader.playtest(root, PlayPolicy::First, 8)?;
    assert_eq!(
        walk.visits
            .iter()
            .map(|visit| visit.chosen)
            .collect::<Vec<_>>(),
        [Some(0), Some(0), Some(0), None]
    );
    assert_eq!(walk.stop, PlayStop::Ending);
    let report = reader.play_report(root, 2)?;
    assert!(report.coverage.incomplete.is_none());
    assert!(
        report
            .coverage
            .gaps
            .iter()
            .any(|gap| gap.label.as_deref() == Some("Spend")
                && gap.reachable == Some(true)
                && gap.witness.is_some())
    );
    Ok(())
}

#[test]
fn convergence_reports_different_counter_values_including_zero() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (_, mut graph) = setup(root)?;
    let start = graph.entry.clone().unwrap();
    let end = graph.choices[&start][0].to.clone();
    let ending = graph.choices[&start][1].to.clone();
    assert_eq!(end, start);
    graph.add_choice(&start, "Keep", &ending)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut zero = reader.route().unwrap();
    follow(&mut zero, &reader, "Empty");
    zero.save(root, "zero")?;
    let mut one = reader.route().unwrap();
    follow(&mut one, &reader, "Earn");
    follow(&mut one, &reader, "Keep");
    let report = reader.convergence(root, &one, "zero", &Viewpoint::Reader)?;
    assert!(report.current_only.contains(&RouteFinding::Counter {
        id: "coins".into(),
        value: 1
    }));
    assert!(report.saved_only.contains(&RouteFinding::Counter {
        id: "coins".into(),
        value: 0
    }));
    Ok(())
}

#[test]
fn malformed_counter_rules_are_rejected_and_old_empty_rules_stay_empty() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, graph) = setup(root)?;
    let start = &book.scenes[0].id;
    for invalid in [
        CounterRule {
            id: "bad id".into(),
            ..rule(0, 9999, None, None)
        },
        rule(2, 1, None, None),
        rule(0, 10000, None, None),
        rule(0, 9999, Some(10000), None),
        rule(0, 9999, Some(1), Some(1)),
    ] {
        let mut bad = graph.clone();
        bad.choices.get_mut(start).unwrap()[0].rules.counter = Some(invalid);
        assert!(bad.save(root).is_err());
    }
    let old: qt_novel::ChoiceRules = serde_json::from_str("{}")?;
    assert!(old.is_empty());
    assert_eq!(serde_json::to_string(&old)?, "{}");
    Ok(())
}

#[test]
fn legacy_checkpoint_cannot_infer_a_new_counter_effect() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, mut graph) = setup(root)?;
    let start = &book.scenes[0].id;
    graph.choices.get_mut(start).unwrap()[0].rules.counter = None;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    follow(&mut route, &reader, "Earn");
    route.save(root, "legacy")?;
    let path = root.join(".qt/reading-routes.json");
    let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    saved["routes"]["legacy"]
        .as_object_mut()
        .unwrap()
        .remove("rule_revisions");
    let legacy = serde_json::to_vec(&saved)?;
    fs::write(&path, &legacy)?;
    Reader::resume(root, "legacy")?;
    graph.choices.get_mut(start).unwrap()[0].rules.counter = Some(rule(0, 1, None, Some(1)));
    graph.save(root)?;
    assert!(
        Reader::resume(root, "legacy")
            .unwrap_err()
            .to_string()
            .contains("counter")
    );
    assert_eq!(fs::read(path)?, legacy);
    Ok(())
}
