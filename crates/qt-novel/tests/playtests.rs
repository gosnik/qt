use anyhow::Result;
use qt_novel::{Book, PlayPolicy, PlayStop, ProseVariant, Reader, ReaderPage, StoryStructure};
use std::{fs, path::Path};

fn manuscript(root: &Path, count: usize) -> Result<Vec<String>> {
    let mut book = Book::create(root, "Playtest")?;
    for n in 1..count {
        book.add_scene(root, &format!("Scene {n}"))?;
    }
    for (n, scene) in book.scenes.iter().enumerate() {
        fs::write(root.join(scene.path()), format!("Prose {n}"))?;
    }
    Ok(book.scenes.into_iter().map(|scene| scene.id).collect())
}

fn graph(root: &Path, ids: &[String], choices: serde_json::Value, endings: &[&str]) -> Result<()> {
    let graph: StoryStructure = serde_json::from_value(serde_json::json!({
        "entry": ids[0], "choices": choices, "endings": endings
    }))?;
    graph.save(root)
}

#[test]
fn policies_match_preview_and_leave_saved_checkpoint_untouched() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (a, b, c) = (&ids[0], &ids[1], &ids[2]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (a): [{"label":"Again","to":a}, {"label":"Left","to":b}, {"label":"Right","to":c}],
            (b): [{"label":"Finish","to":c}]
        }),
        &[c],
    )?;
    let reader = Reader::load(root)?;
    let mut checkpoint = reader.route().unwrap();
    let ReaderPage::Scene { choices, .. } = reader.route_page(&checkpoint) else {
        panic!()
    };
    checkpoint.follow(&choices[1]);
    checkpoint.save(root, "existing")?;
    for (policy, chosen, expected) in [
        (PlayPolicy::First, 0, vec![a.clone(), a.clone()]),
        (PlayPolicy::Last, 2, vec![a.clone(), c.clone()]),
        (
            PlayPolicy::Explore,
            1,
            vec![a.clone(), b.clone(), c.clone()],
        ),
    ] {
        let run = reader.playtest(root, policy, 20)?;
        assert_eq!(run.visits[0].chosen, Some(chosen));
        assert_eq!(
            run.visits
                .iter()
                .map(|v| v.scene.clone())
                .collect::<Vec<_>>(),
            expected
        );
        let mut route = reader.route().unwrap();
        for visit in &run.visits {
            let ReaderPage::Scene {
                id,
                markdown,
                choices,
                blocked,
                ..
            } = reader.route_page(&route)
            else {
                panic!()
            };
            assert_eq!(visit.scene, id);
            assert_eq!(visit.markdown, markdown);
            assert_eq!(
                visit.offered,
                choices.iter().map(|c| c.label.clone()).collect::<Vec<_>>()
            );
            assert_eq!(
                visit.destinations,
                choices.iter().map(|c| c.to.clone()).collect::<Vec<_>>()
            );
            assert_eq!(visit.blocked, blocked);
            if let Some(index) = visit.chosen {
                route.follow(&choices[index]);
            }
        }
        if chosen == 0 {
            assert!(matches!(run.stop, PlayStop::Loop { first_visit: 1 }));
        } else {
            assert!(matches!(run.stop, PlayStop::Ending));
        }
        assert_eq!(
            qt_novel::ReadingRoute::load_checkpoint(root, "existing")?,
            checkpoint
        );
    }
    Ok(())
}

#[test]
fn revisiting_with_changed_flags_and_relationships_is_not_a_loop() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 2)?;
    let (a, end) = (&ids[0], &ids[1]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (a): [
                {"label":"Finish","to":end,"requires":["key"],"rules":{"requires_relationships":{"Ada>Kit":"trust"}}},
                {"label":"Return","to":a,"rules":{"grant":["key"],"relationships":{"Ada>Kit":"trust"}}}
            ]
        }),
        &[end],
    )?;
    let reader = Reader::load(root)?;
    let run = reader.playtest(root, PlayPolicy::First, 10)?;
    assert!(matches!(run.stop, PlayStop::Ending));
    assert_eq!(
        run.visits
            .iter()
            .map(|v| v.scene.as_str())
            .collect::<Vec<_>>(),
        [a.as_str(), a.as_str(), end.as_str()]
    );
    assert_eq!(run.visits[0].blocked, 1);
    assert_eq!(run.visits[1].blocked, 0);
    Ok(())
}

#[test]
fn distinguishes_blocked_dead_end_missing_and_budget() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (a, b, end) = (&ids[0], &ids[1], &ids[2]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (a): [{"label":"Go","to":b}],
            (b): [{"label":"Locked","to":end,"requires":["key"]}]
        }),
        &[end],
    )?;
    let reader = Reader::load(root)?;
    let blocked = reader.playtest(root, PlayPolicy::First, 10)?;
    assert!(matches!(blocked.stop, PlayStop::Blocked));
    assert_eq!(blocked.visits.last().unwrap().blocked, 1);
    assert!(matches!(
        reader.playtest(root, PlayPolicy::First, 1)?.stop,
        PlayStop::VisitLimit
    ));
    assert!(reader.playtest(root, PlayPolicy::First, 0).is_err());
    assert!(reader.playtest(root, PlayPolicy::First, 513).is_err());

    graph(
        root,
        &ids,
        serde_json::json!({(a): [{"label":"Go","to":b}]}),
        &[end],
    )?;
    assert!(matches!(
        Reader::load(root)?
            .playtest(root, PlayPolicy::First, 10)?
            .stop,
        PlayStop::DeadEnd
    ));
    graph(
        root,
        &ids,
        serde_json::json!({(a): [{"label":"Go","to":"missing"}]}),
        &[end],
    )?;
    let missing = Reader::load(root)?.playtest(root, PlayPolicy::First, 10)?;
    assert!(matches!(missing.stop, PlayStop::MissingScene(ref id) if id == "missing"));
    assert_eq!(missing.visits.len(), 1);
    assert_eq!(missing.visits[0].chosen, Some(0));
    Ok(())
}

#[test]
fn linear_preview_and_stale_snapshot() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let reader = Reader::load(root)?;
    let run = reader.playtest(root, PlayPolicy::First, 10)?;
    assert!(matches!(run.stop, PlayStop::Ending));
    assert_eq!(
        run.visits
            .iter()
            .map(|v| v.scene.clone())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(run.visits[0].offered, ["Continue"]);
    let book = Book::load(root)?;
    fs::write(root.join(book.scenes[1].path()), "Changed after loading")?;
    assert!(reader.playtest(root, PlayPolicy::First, 10).is_err());
    Ok(())
}

#[test]
fn conditional_passage_matches_preview_on_each_arrival() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (a, b, end) = (&ids[0], &ids[1], &ids[2]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (a): [{"label":"Take","to":b,"rules":{"grant":["key"]}}, {"label":"Leave","to":b}],
            (b): [{"label":"Return","to":a,"rules":{"remove":["key"]}}, {"label":"Finish","to":end}]
        }),
        &[end],
    )?;
    let reader = Reader::load(root)?;
    let mut base = reader.route().unwrap();
    let ReaderPage::Scene { choices, .. } = reader.route_page(&base) else {
        panic!()
    };
    base.follow(&choices[1]);
    base.save(root, "base")?;
    let mut keyed = reader.route().unwrap();
    let ReaderPage::Scene { choices, .. } = reader.route_page(&keyed) else {
        panic!()
    };
    keyed.follow(&choices[0]);
    let preview = reader.preview_variant(
        root,
        &keyed,
        "base",
        ProseVariant {
            flag: "key".into(),
            markdown: "The key lights the bridge.".into(),
        },
    )?;
    let reader = std::sync::Arc::new(reader.approve_variant(root, &preview)?);
    let keyed_turn = reader.prepare_model_turn(root, &keyed)?;
    assert!(keyed_turn.prompt().contains("The key lights the bridge."));
    assert!(!keyed_turn.prompt().contains("Prose 1"));
    let base_turn = reader.prepare_model_turn(root, &base)?;
    assert!(!base_turn.prompt().contains("The key lights the bridge."));
    assert!(base_turn.prompt().contains("Prose 1"));
    let run = reader.playtest(root, PlayPolicy::First, 10)?;
    let mut route = reader.route().unwrap();
    for visit in &run.visits {
        let ReaderPage::Scene {
            markdown, choices, ..
        } = reader.route_page(&route)
        else {
            panic!()
        };
        assert_eq!(visit.markdown, markdown);
        if let Some(index) = visit.chosen {
            route.follow(&choices[index]);
        }
    }
    assert_eq!(run.visits[1].markdown, "The key lights the bridge.");
    let book = Book::load(root)?;
    fs::write(root.join(book.scenes[1].path()), "Changed after approval")?;
    let stale = Reader::load(root)?.playtest(root, PlayPolicy::First, 10)?;
    assert_eq!(stale.stop, PlayStop::StalePassage(b.clone()));
    assert_eq!(stale.visits.len(), 1);
    assert_eq!(stale.visits[0].chosen, Some(0));
    assert!(matches!(run.stop, PlayStop::Loop { .. }));
    Ok(())
}

#[test]
fn repeatable_runs_follow_an_offered_exit_on_a_conflicting_ending() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 2)?;
    let (entry, end) = (&ids[0], &ids[1]);
    graph(
        root,
        &ids,
        serde_json::json!({(entry):[{"label":"Onward","to":end}]}),
        &[entry, end],
    )?;
    let reader = Reader::load(root)?;
    let runs = reader.playtests(root, 2)?;
    assert_eq!(runs, reader.playtests(root, 2)?);
    for run in runs {
        assert_eq!(run.stop, PlayStop::Ending);
        assert_eq!(run.visits[0].chosen, Some(0));
        assert_eq!(run.visits[1].scene, *end);
    }
    assert!(!root.join(".qt/reading-routes.json").exists());
    Ok(())
}

#[test]
fn excessive_evidence_returns_only_the_complete_prefix() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    manuscript(root, 2)?;
    let book = Book::load(root)?;
    let oversized = "桜".repeat(1_400_000);
    fs::write(root.join(book.scenes[1].path()), &oversized)?;
    let reader = Reader::load(root)?;
    let result = reader.playtest(root, PlayPolicy::First, 10)?;
    assert_eq!(result.stop, PlayStop::WorkLimit);
    assert_eq!(result.visits.len(), 1);
    assert_eq!(result.visits[0].chosen, Some(0));
    fs::write(root.join(book.scenes[0].path()), &oversized)?;
    let result = Reader::load(root)?.playtest(root, PlayPolicy::First, 10)?;
    assert!(result.visits.is_empty());
    assert_eq!(result.stop, PlayStop::WorkLimit);
    Ok(())
}

#[test]
fn automatic_contract_checks_match_manual_arrivals_without_author_guidance() -> Result<()> {
    use qt_novel::PassageContract;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (start, gate, end) = (&ids[0], &ids[1], &ids[2]);
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    graph.add_choice(start, "Run", gate)?;
    graph.add_choice(start, "Prepare", gate)?;
    graph.choices.get_mut(start).unwrap()[1]
        .rules
        .grant
        .insert("map".into());
    graph
        .discoveries
        .insert(gate.clone(), ["map".into()].into());
    graph.add_choice(gate, "Leave", end)?;
    graph.add_choice(gate, "Return", gate)?;
    graph.choices.get_mut(gate).unwrap()[0]
        .requires
        .insert("ready".into());
    graph.choices.get_mut(gate).unwrap()[1]
        .rules
        .grant
        .insert("ready".into());
    graph.toggle_ending(end)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let guidance = "Private author guidance";
    let pin = reader.passage_contract(root, &route)?.pin();
    reader.save_passage_contract(
        root,
        &route,
        &pin,
        Some(PassageContract {
            tone: guidance.into(),
            ..Default::default()
        }),
    )?;
    route.follow(&graph.choices[start][0]);
    let pin = reader.passage_contract(root, &route)?.pin();
    reader.save_passage_contract(
        root,
        &route,
        &pin,
        Some(PassageContract {
            requires: ["map".into()].into(),
            outcomes: ["map".into()].into(),
            choices: ["Leave".into()].into(),
            objective: guidance.into(),
            ..Default::default()
        }),
    )?;
    route.follow(&graph.choices[gate][1]);
    let expected = reader.passage_contract(root, &route)?.checks;
    let runs = reader.playtests(root, 16)?;
    assert!(!format!("{runs:?}").contains(guidance));
    let first = &runs[0];
    assert!(!first.visits[0].contract.as_ref().unwrap().has_rules);
    assert_eq!(first.visits[1].contract.as_ref(), Some(&expected[0]));
    assert_eq!(first.visits[2].contract.as_ref(), Some(&expected[1]));
    assert_eq!(expected[0].missing, ["map"]);
    assert_eq!(expected[0].unavailable, ["Leave"]);
    assert!(expected[0].unmet.is_empty());
    assert!(expected[1].satisfied());
    let prepared = runs[1].visits[1].contract.as_ref().unwrap();
    assert!(prepared.missing.is_empty());
    let incomplete = reader.playtest(root, PlayPolicy::First, 2)?;
    assert_eq!(incomplete.stop, PlayStop::VisitLimit);
    assert_eq!(incomplete.visits[1].contract.as_ref(), Some(&expected[0]));
    assert!(!root.join(".qt/reading-routes.json").exists());
    Ok(())
}

#[test]
fn coverage_tracks_original_slots_and_stateful_revisits() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (start, end, alternate) = (&ids[0], &ids[1], &ids[2]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (start): [
                {"label":"Shortcut","to":end,"requires":["key"]},
                {"label":"Return","to":start,"rules":{"grant":["key"]}},
                {"label":"Same","to":end,"requires":["key"]},
                {"label":"Other","to":end,"requires":["key"]},
                {"label":"Never","to":alternate,"requires":["impossible"]}
            ]
        }),
        &[end, alternate],
    )?;
    let report = Reader::load(root)?.play_report(root, 10)?;
    let coverage = report.coverage;
    assert!(coverage.incomplete.is_none());
    assert!(coverage.gaps.iter().any(|gap| gap.scene == *start
        && gap.choice == Some(2)
        && gap.reachable == Some(true)
        && gap.witness.is_some()));
    assert!(
        coverage.gaps.iter().any(|gap| gap.scene == *start
            && gap.choice == Some(4)
            && gap.reachable == Some(false))
    );
    Ok(())
}

#[test]
fn coverage_reports_unsampled_ending() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 4)?;
    let (start, left, middle, right) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (start): [
                {"label":"Left","to":left},
                {"label":"Middle","to":middle},
                {"label":"Right","to":right}
            ]
        }),
        &[left, middle, right],
    )?;
    let coverage = Reader::load(root)?.play_report(root, 10)?.coverage;
    assert_eq!(coverage.endings.total, 3);
    assert!(coverage.endings.hit < coverage.endings.total);
    assert!(
        coverage
            .gaps
            .iter()
            .any(|gap| gap.ending && gap.reachable == Some(true) && gap.witness.is_some())
    );
    Ok(())
}

#[test]
fn coverage_distinguishes_sample_limit_from_missing_destination() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 4)?;
    let reader = Reader::load(root)?;
    let coverage = reader.play_report(root, 1)?.coverage;
    assert!(coverage.incomplete.is_none());
    assert_eq!((coverage.scenes.hit, coverage.scenes.total), (1, 4));
    assert_eq!((coverage.choices.hit, coverage.choices.total), (0, 3));
    assert_eq!((coverage.endings.hit, coverage.endings.total), (0, 1));
    assert_eq!(coverage.gaps.len(), 7);
    assert!(
        coverage
            .gaps
            .iter()
            .all(|gap| gap.reachable == Some(true) && gap.witness.is_some())
    );

    graph(
        root,
        &ids,
        serde_json::json!({(ids[0].clone()): [{"label":"Missing","to":"missing"}]}),
        &[&ids[3]],
    )?;
    let coverage = Reader::load(root)?.play_report(root, 10)?.coverage;
    assert!(coverage.incomplete.is_some());
    assert!(
        coverage
            .gaps
            .iter()
            .all(|gap| gap.reachable.is_none() && gap.witness.is_none())
    );
    Ok(())
}

#[test]
fn coverage_preserves_samples_when_state_search_exhausts_its_budget() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 2)?;
    let toggles: Vec<_> = (0..17)
        .map(|i| {
            let key = format!("k{i}");
            serde_json::json!({"label":key, "to":ids[0], "rules":{"forbids":[key],"grant":[key]}})
        })
        .collect();
    graph(
        root,
        &ids,
        serde_json::json!({(ids[0].clone()):toggles}),
        &[&ids[1]],
    )?;
    let report = Reader::load(root)?.play_report(root, 2)?;
    assert!(
        report
            .coverage
            .incomplete
            .as_deref()
            .unwrap()
            .contains("combinations")
    );
    assert_eq!(report.coverage.choices.hit, 2);
    assert!(
        report
            .coverage
            .gaps
            .iter()
            .all(|gap| gap.reachable.is_none())
    );
    Ok(())
}

#[test]
fn model_reader_turns_disclose_only_visited_prose_and_preserve_checkpoint() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 3)?;
    let (start, next, end) = (&ids[0], &ids[1], &ids[2]);
    graph(
        root,
        &ids,
        serde_json::json!({
            (start): [{"label":"Secret","to":end,"requires":["hidden"]},{"label":"Continue","to":next}],
            (next): [{"label":"Finish","to":end}]
        }),
        &[end],
    )?;
    let reader = std::sync::Arc::new(Reader::load(root)?);
    let route = reader.route().unwrap();
    route.save(root, "existing")?;
    let turn = reader.prepare_model_turn(root, &route)?;
    let prompt = turn.prompt().to_string();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&prompt)?,
        serde_json::json!({"visits":[{"visit":1,"markdown":"Prose 0"}],"choices":["Continue"]})
    );
    assert!(
        turn.accept(
            root,
            r#"{"visit":1,"quote":"Prose 0","reaction":"A hidden passage","choice":2}"#
        )
        .is_err()
    );
    assert!(prompt.contains("Prose 0"));
    assert!(!prompt.contains("Prose 1"));
    assert!(!prompt.contains("Prose 2"));
    turn.verify(root)?;
    let first = turn.accept(
        root,
        r#"{"visit":1,"quote":"Prose 0","reaction":"I want to continue.","choice":1}"#,
    )?;
    assert_eq!(first.visit, 1);
    assert_eq!(first.quote, "Prose 0");
    assert_eq!(first.choice.as_deref(), Some("Continue"));
    let next_route = first.next.unwrap();
    let turn = reader.prepare_model_turn(root, &next_route)?;
    let prompt = turn.prompt().to_string();
    assert!(!prompt.contains("I want to continue."));
    assert!(prompt.contains("Prose 0") && prompt.contains("Prose 1"));
    assert!(!prompt.contains("Prose 2"));
    let second = turn.accept(
        root,
        r#"{"visit":2,"quote":"Prose 1","reaction":"Continue to the ending.","choice":1}"#,
    )?;
    let turn = reader.prepare_model_turn(root, &second.next.unwrap())?;
    let ending = turn.accept(
        root,
        r#"{"visit":3,"quote":"Prose 2","reaction":"The story ends.","choice":null}"#,
    )?;
    assert!(ending.next.is_none());
    assert!(ending.choice.is_none());
    assert_eq!(
        qt_novel::ReadingRoute::load_checkpoint(root, "existing")?,
        route
    );
    Ok(())
}

#[test]
fn model_reader_rejects_forged_and_stale_replies() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    manuscript(root, 2)?;
    let reader = std::sync::Arc::new(Reader::load(root)?);
    let route = reader.route().unwrap();
    let turn = reader.prepare_model_turn(root, &route)?;
    for reply in [
        r#"{"visit":2,"quote":"Prose 0","reaction":"Yes","choice":1}"#,
        r#"{"visit":1,"quote":"Invented prose","reaction":"Yes","choice":1}"#,
        r#"{"visit":1,"quote":"Prose 0","reaction":"","choice":1}"#,
        r#"{"visit":1,"quote":"Prose 0","reaction":"Yes","choice":0}"#,
        r#"{"visit":1,"quote":"Prose 0","reaction":"Yes","choice":null}"#,
        r#"{"visit":1,"quote":"Prose 0","reaction":"Yes","choice":1,"extra":true}"#,
    ] {
        assert!(turn.accept(root, reply).is_err());
    }
    let book = Book::load(root)?;
    fs::write(root.join(book.scenes[0].path()), "Changed prose")?;
    assert!(turn.verify(root).is_err());
    assert!(
        turn.accept(
            root,
            r#"{"visit":1,"quote":"Prose 0","reaction":"Yes","choice":1}"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn converging_routes_explain_contract_evidence_and_editorial_beats() -> Result<()> {
    use qt_novel::{PassageContract, ReviewMode};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let ids = manuscript(root, 4)?;
    let (start, left, right, merge) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let mut book = Book::load(root)?;
    book.scenes[1].day = 3;
    book.scenes[3].day = 2;
    book.save(root)?;
    for (scene, prose) in book.scenes.iter().zip([
        "Mara feared the crossing.",
        "Mara found the secret chart.",
        "The public road lay open.",
        "Mara feared the crossing.",
    ]) {
        fs::write(root.join(scene.path()), prose)?;
    }
    let mut graph = StoryStructure::default();
    graph.set_entry(start);
    graph.add_choice(start, "Search", left)?;
    graph.add_choice(start, "Walk", right)?;
    graph.add_choice(left, "Burn map", merge)?;
    graph.add_choice(right, "Arrive", merge)?;
    graph.choices.get_mut(start).unwrap()[0]
        .rules
        .grant
        .insert("map".into());
    graph.choices.get_mut(left).unwrap()[0]
        .rules
        .remove
        .insert("map".into());
    graph
        .discoveries
        .insert(left.clone(), ["secret".into()].into());
    graph.toggle_ending(merge)?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut searched = reader.route().unwrap();
    searched.follow(&graph.choices[start][0]);
    searched.follow(&graph.choices[left][0]);
    let mut walked = reader.route().unwrap();
    walked.follow(&graph.choices[start][1]);
    walked.follow(&graph.choices[right][0]);
    let empty = reader.passage_contract(root, &searched)?;
    reader.save_passage_contract(
        root,
        &searched,
        &empty.pin(),
        Some(PassageContract {
            requires: ["map".into()].into(),
            forbids: ["secret".into()].into(),
            ..Default::default()
        }),
    )?;
    let manual = reader.passage_contract(root, &searched)?;
    let other = reader.passage_contract(root, &walked)?;
    let check = &manual.checks[0];
    assert_eq!(check.missing, ["map"]);
    assert_eq!(check.forbidden, ["secret"]);
    assert!(other.checks[0].forbidden.is_empty());
    for (flag, event, visit) in [
        ("map", "gained", "visit 2"),
        ("secret", "discovered", "visit 2"),
        ("map", "lost", "visit 3"),
    ] {
        assert!(
            check
                .evidence
                .iter()
                .any(|line| line.contains(flag) && line.contains(event) && line.contains(visit)),
            "Missing {flag} {event} {visit}: {:?}",
            check.evidence
        );
    }
    let run = reader.playtest(root, PlayPolicy::First, 10)?;
    assert_eq!(run.visits.last().unwrap().contract.as_ref().unwrap(), check);
    assert_eq!(run.visits[2].repeated_from, Some(1));
    assert_eq!((run.visits[1].day, run.visits[2].day), (3, 2));
    let run = reader.playtest(root, PlayPolicy::Last, 10)?;
    assert_eq!(
        run.visits.last().unwrap().contract.as_ref().unwrap(),
        &other.checks[0]
    );
    for mode in [ReviewMode::Continuity, ReviewMode::Narrative] {
        let review = reader.prepare_review(root, &searched, mode)?;
        let reply = serde_json::json!({"findings":[{
            "visit":3,"scene":merge,"quote":"Mara feared the crossing.",
            "earlier":{"visit":1,"scene":start,"quote":"Mara feared the crossing."},
            "advice":"The fear returns without a new consequence."
        }]});
        let mut reply = reply;
        if mode == ReviewMode::Continuity {
            reply["findings"][0]["advice"] = serde_json::json!(
                "Check whether the crossing intentionally repeats after the search."
            );
            reply["findings"][0]
                .as_object_mut()
                .unwrap()
                .remove("earlier");
        }
        assert!(review.parse(&reply.to_string()).is_ok());
        let mut off_path = reply.clone();
        if mode == ReviewMode::Continuity {
            off_path["findings"][0]["visit"] = serde_json::json!(2);
            off_path["findings"][0]["scene"] = serde_json::json!(right);
            off_path["findings"][0]["quote"] = serde_json::json!("The public road lay open.");
        } else {
            off_path["findings"][0]["earlier"] = serde_json::json!({
                "visit":2,"scene":right,"quote":"The public road lay open."
            });
        }
        assert!(review.parse(&off_path.to_string()).is_err());
    }
    Ok(())
}
