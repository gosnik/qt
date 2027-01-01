use anyhow::Result;
use qt_novel::{
    Book, Reader, StoryStructure, ThreadAction, ThreadPlan, ThreadState,
    story_context::{ActiveRoute, Evidence, Options, Request, Task},
    story_ledger::Audience,
};
use std::{fs, path::Path};

const FILE: &str = ".qt/novelist/story-threads.json";

fn setup(root: &Path) -> Result<(Book, StoryStructure)> {
    let mut book = Book::create(root, "Bridge")?;
    book.add_scene(root, "Bridge")?;
    book.add_scene(root, "Home")?;
    for scene in &book.scenes {
        fs::write(root.join(scene.path()), &scene.title)?;
    }
    let [start, bridge, home] = std::array::from_fn(|i| book.scenes[i].id.clone());
    let mut graph = StoryStructure::default();
    graph.set_entry(&start);
    graph.add_choice(&start, "Hurry", &bridge)?;
    graph.add_choice(&start, "Prepare", &bridge)?;
    graph.add_choice(&bridge, "Return", &start)?;
    graph.add_choice(&bridge, "Leave", &home)?;
    graph.toggle_ending(&home)?;
    graph.save(root)?;
    Ok((book, graph))
}

#[test]
fn threads_are_route_scoped_and_repeated_visits_have_distinct_beats() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (_, graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let start = reader.route().unwrap();
    let mut hurry = start.clone();
    let mut prepare = start.clone();
    let entry = graph.entry.as_ref().unwrap();
    hurry.follow(&graph.choices[entry][0]);
    prepare.follow(&graph.choices[entry][1]);
    let empty = reader.story_threads(root, &hurry)?;
    assert!(empty.threads.is_empty());
    assert!(!root.join(FILE).exists());
    let opened = reader.save_thread(
        root,
        &hurry,
        &empty,
        ThreadAction::Open(ThreadPlan {
            title: "The missing map".into(),
            ..Default::default()
        }),
    )?;
    let id = opened.threads[0].id;
    assert_eq!(opened.threads[0].state, ThreadState::Open);
    assert!(reader.story_threads(root, &prepare)?.threads.is_empty());
    let dormant = reader.save_thread(
        root,
        &hurry,
        &opened,
        ThreadAction::Beat {
            id,
            state: ThreadState::Dormant,
            note: "Wait".into(),
        },
    )?;
    assert_eq!(dormant.threads[0].state, ThreadState::Dormant);
    let bridge = graph.choices[entry][0].to.clone();
    hurry.follow(&graph.choices[&bridge][0]);
    hurry.follow(&graph.choices[entry][0]);
    let revisited = reader.story_threads(root, &hurry)?;
    let resolved = reader.save_thread(
        root,
        &hurry,
        &revisited,
        ThreadAction::Beat {
            id,
            state: ThreadState::Resolved,
            note: "Found it".into(),
        },
    )?;
    assert_eq!(resolved.threads[0].state, ThreadState::Resolved);
    assert!(resolved.threads[0].last > resolved.threads[0].opened);
    assert!(
        reader
            .save_thread(
                root,
                &hurry,
                &opened,
                ThreadAction::Beat {
                    id,
                    state: ThreadState::Open,
                    note: "Stale".into()
                }
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn threads_restore_and_fork_with_manuscript() -> Result<()> {
    for linked in [true, false] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::write(root.join("draft.md"), "Plain draft.")?;
        let book = if linked {
            Book::start_project(
                root,
                Some(("draft.md".into(), "Start".into(), "One".into())),
            )?
        } else {
            Book::create(root, "Start")?
        };
        let reader = Reader::load(root)?;
        let route = reader.route().unwrap();
        let empty = reader.story_threads(root, &route)?;
        let prior = book.create_snapshot(root, "legacy")?;
        let saved = reader.save_thread(
            root,
            &route,
            &empty,
            ThreadAction::Open(ThreadPlan {
                title: "A question".into(),
                ..Default::default()
            }),
        )?;
        let snap = book.create_snapshot(root, "saved")?;
        let alternate = book.create_alternate(root, "alternate")?;
        let other = root.join(".qt/alternates").join(alternate.id);
        let fork = Reader::load(&other)?;
        let fork_route = fork.route().unwrap();
        let fork_board = fork.story_threads(&other, &fork_route)?;
        assert_eq!(fork_board.threads[0].plan.title, "A question");
        fork.save_thread(
            &other,
            &fork_route,
            &fork_board,
            ThreadAction::Beat {
                id: fork_board.threads[0].id,
                state: ThreadState::Resolved,
                note: "Answer".into(),
            },
        )?;
        assert_eq!(
            reader.story_threads(root, &route)?.threads[0].state,
            ThreadState::Open
        );
        reader.save_thread(
            root,
            &route,
            &saved,
            ThreadAction::Beat {
                id: saved.threads[0].id,
                state: ThreadState::Dormant,
                note: "Wait".into(),
            },
        )?;
        Book::restore_snapshot(root, &snap.id)?;
        assert_eq!(
            reader.story_threads(root, &route)?.threads[0].state,
            ThreadState::Open
        );
        Book::restore_snapshot(root, &prior.id)?;
        assert!(!root.join(FILE).exists());
        assert_eq!(fs::read_to_string(root.join("draft.md"))?, "Plain draft.");
    }
    Ok(())
}

#[test]
fn source_edits_invalidate_thread_writes_without_mutating_ledger() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, _) = setup(root)?;
    let reader = Reader::load(root)?;
    let route = reader.route().unwrap();
    let empty = reader.story_threads(root, &route)?;
    let saved = reader.save_thread(
        root,
        &route,
        &empty,
        ThreadAction::Open(ThreadPlan {
            title: "Question".into(),
            ..Default::default()
        }),
    )?;
    let bytes = fs::read(root.join(FILE))?;
    fs::write(root.join(book.scenes[0].path()), "Changed source")?;
    assert!(
        reader
            .save_thread(
                root,
                &route,
                &saved,
                ThreadAction::Beat {
                    id: saved.threads[0].id,
                    state: ThreadState::Resolved,
                    note: "Answer".into()
                }
            )
            .is_err()
    );
    assert_eq!(bytes, fs::read(root.join(FILE))?);
    let fresh = Reader::load(root)?;
    let board = fresh.story_threads(root, &route)?;
    assert_eq!(board.threads[0].stale_since, Some(1));
    let id = board.threads[0].id;
    let fixed = fresh.save_thread(root, &route, &board, ThreadAction::Confirm { id })?;
    assert!(!fixed.threads[0].stale);
    assert!(
        fresh
            .save_thread(root, &route, &board, ThreadAction::Confirm { id })
            .is_err()
    );
    Ok(())
}

#[test]
fn planning_context_projects_threads_choices_and_transition_evidence() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, mut graph) = setup(root)?;
    let entry = graph.entry.as_ref().unwrap();
    let choices = graph.choices.get_mut(entry).unwrap();
    choices[0]
        .rules
        .relationships
        .insert("Ada>Kit".into(), "allies".into());
    choices[0].rules.grant.insert("unrelatedflag".into());
    choices[1]
        .rules
        .relationships
        .insert("Ada>Kit".into(), "rivals".into());
    graph.save(root)?;
    let reader = std::sync::Arc::new(Reader::load(root)?);
    let mut other = reader.route().unwrap();
    other.follow(&graph.choices[entry][1]);
    other.save(root, "other")?;
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[entry][0]);
    route.save(root, "plan-route")?;
    let board = reader.story_threads(root, &route)?;
    let board = reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "Missing map".into(),
            payoff: "Find the bridge map".into(),
            ..Default::default()
        }),
    )?;
    let id = board.threads[0].id;
    reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Beat {
            id,
            state: ThreadState::Open,
            note: "The latest clue points home".into(),
        },
    )?;
    let mut future = route.clone();
    future.follow(&graph.choices[&book.scenes[1].id][1]);
    let future_board = reader.story_threads(root, &future)?;
    reader.save_thread(
        root,
        &future,
        &future_board,
        ThreadAction::Beat {
            id,
            state: ThreadState::Resolved,
            note: "Future ending".into(),
        },
    )?;
    let req = Request {
        options: Options {
            task: Task::Plan,
            audience: Audience::Author,
            route: Some("plan-route".into()),
            ..Default::default()
        },
        path: book.scenes[1].path(),
        prose: "Bridge".into(),
        span: None,
        context_window: 32768,
        output_reserve: 1024,
    };
    let preview = req.preview(root)?;
    assert_eq!(preview.sections.len(), 1);
    let sources = preview.planning_sources();
    assert_eq!(sources.len(), 2);
    let thread = preview.planning_expansion(0).unwrap();
    assert!(matches!(thread.kind(), Evidence::Thread { id: 1 }));
    let change = preview.planning_expansion(1).unwrap();
    assert!(matches!(
        change.kind(),
        Evidence::Relationship { visit: 2, .. }
    ));
    for text in [
        "Missing map",
        "allies",
        "unrelatedflag",
        "rivals",
        "plan-route",
    ] {
        assert!(!preview.prompt.contains(text));
    }
    let expanded = req.expand(root, &preview, &thread)?;
    assert!(expanded.prompt.contains("The latest clue"));
    assert!(expanded.prompt.contains("Find the bridge map"));
    assert!(!expanded.prompt.contains("allies"));
    assert!(expanded.planning_expansion(0).is_none());
    let both = req.expand(root, &expanded, &change)?;
    assert!(both.prompt.contains("Ada → Kit · unset → allies"));
    for text in [
        "rivals",
        "unrelatedflag",
        "Prepare",
        "Hurry",
        "scene-002",
        "plan-route",
    ] {
        assert!(!both.prompt.contains(text));
    }
    assert!(!both.prompt.contains("Future ending"));
    req.verify(root, &both)?;
    req.save_preview(root, &both, "fixture", "test")?;
    assert_eq!(req.reopen_preview(root, "fixture", "test")?, both);
    use qt_novel::story_context::{PreviewAccess, preview_report};
    let paths: Vec<_> = book.scenes.iter().map(|s| s.path()).collect();
    let access = PreviewAccess {
        routes: true,
        threads: true,
        style: false,
    };
    let hidden = preview_report(
        root,
        &paths,
        PreviewAccess {
            threads: false,
            ..access
        },
    )?;
    assert_eq!(hidden.restricted, 1);
    assert!(hidden.tasks.is_empty());
    let scan = || preview_report(root, &paths, access);
    assert!(scan()?.tasks[0].changed.is_empty());
    assert!(req.remove_planning_source(root, &both, 0).is_err());
    assert!(req.remove_planning_source(root, &both, usize::MAX).is_err());
    let alone = req.remove_planning_source(root, &both, 1)?;
    assert_eq!(alone, req.expand(root, &preview, &change)?);
    assert!(!alone.prompt.contains("Missing map"));
    let empty = req.remove_planning_source(root, &alone, 1)?;
    assert_eq!(empty, preview);
    let mut excluded = req.clone();
    excluded
        .options
        .excluded
        .insert(expanded.sections.last().unwrap().key());
    assert!(excluded.preview(root)?.planning_expansion(0).is_none());
    let mut tight = req.clone();
    tight.context_window = expanded.estimated_input + req.output_reserve - 1;
    let small = tight.preview(root)?;
    assert!(
        tight
            .expand(root, &small, &small.planning_expansion(0).unwrap())
            .is_err()
    );
    let mut selected = req.clone();
    selected.span = Some([0, 3]);
    selected.prose = "Bri".into();
    assert!(selected.preview(root)?.planning_sources().is_empty());
    selected.span = None;
    assert!(selected.preview(root)?.planning_sources().is_empty());
    let mut sibling = req.clone();
    sibling.options.route = Some("other".into());
    let alternate = sibling.preview(root)?;
    assert_eq!(alternate.planning_sources().len(), 1);
    assert!(alternate.planning_sources()[0].text.contains("rivals"));
    assert!(sibling.expand(root, &alternate, &thread).is_err());
    assert!(sibling.reopen_preview(root, "fixture", "test").is_err());
    let mut shared = req.clone();
    shared.options.shared_with = Some("other".into());
    assert!(shared.preview(root).is_err());
    for who in [Audience::Reader, Audience::Character("Ada".into())] {
        let mut public = req.clone();
        public.options.audience = who;
        public.options.task = Task::Continue;
        let prose = public.preview(root)?;
        assert!(prose.planning_sources().is_empty());
        assert!(public.expand(root, &prose, &thread).is_err());
        assert!(!prose.prompt.contains("Missing map"));
    }
    let token = std::sync::Arc::new(());
    let mut active = req.clone();
    active.options.route = None;
    active.options.active = Some(ActiveRoute::new(
        root,
        reader.clone(),
        route.clone(),
        &token,
    ));
    let live = active.preview(root)?;
    assert!(active.save_preview(root, &live, "fixture", "test").is_err());
    let planned = active.expand(root, &live, &live.planning_expansion(0).unwrap())?;
    drop(token);
    assert!(active.verify(root, &planned).is_err());
    let board = reader.story_threads(root, &route)?;
    reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Beat {
            id,
            state: ThreadState::Resolved,
            note: "Paid".into(),
        },
    )?;
    assert!(req.accept(root, &both, "discard").is_err());
    assert_eq!(scan()?.tasks[0].changed, [std::path::PathBuf::from(FILE)]);
    assert!(req.reopen_preview(root, "fixture", "test").is_err());
    let updated = req.preview(root)?;
    assert!(updated.planning_sources()[0].text.contains("Paid"));
    assert!(req.expand(root, &updated, &thread).is_err());
    fs::write(root.join(book.scenes[0].path()), "Opening edited")?;
    let stale = req.preview(root)?;
    assert!(
        stale
            .planning_sources()
            .iter()
            .all(|s| !s.text.contains("Missing map"))
    );
    Ok(())
}

#[test]
fn thread_reads_and_writes_preserve_legacy_notebook() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = setup(root)?;
    let notebook = serde_json::to_vec(&serde_json::json!({
        "schema":1,"threads":[{"title":"Notebook promise","opened_scene":book.scenes[0].id,"resolved_scene":book.scenes[1].id,"state":"resolved","extra":"keep me"}]
    }))?;
    fs::write(root.join("story/notes.json"), &notebook)?;
    let reader = std::sync::Arc::new(Reader::load(root)?);
    let mut route = reader.route().unwrap();
    let board = reader.story_threads(root, &route)?;
    assert!(board.legacy[0].contains("Open"));
    let saved = reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "Hidden promise".into(),
            ..Default::default()
        }),
    )?;
    assert_eq!(fs::read(root.join("story/notes.json"))?, notebook);
    let id = saved.threads[0].id;
    let mut other = route.clone();
    let choices = &graph.choices[route.current()];
    route.follow(&choices[0]);
    other.follow(&choices[1]);
    let board = reader.story_threads(root, &route)?;
    assert!(board.legacy[0].contains("Resolved"));
    let payoff = || ThreadAction::Beat {
        id,
        state: ThreadState::Resolved,
        note: "Hidden payoff".into(),
    };
    assert!(reader.save_thread(root, &other, &board, payoff()).is_err());
    reader.save_thread(root, &route, &board, payoff())?;
    assert_eq!(
        reader.story_threads(root, &other)?.threads[0].state,
        ThreadState::Open
    );
    assert!(reader.save_thread(root, &route, &board, payoff()).is_err());
    let model = reader.prepare_model_turn(root, &route)?;
    let review = reader.prepare_review(root, &route, qt_novel::ReviewMode::Narrative)?;
    let html = root.join("preview.html");
    qt_novel::export_interactive_html(root, "bridge", &html)?;
    let exported = fs::read_to_string(html)?;
    for text in [model.prompt(), review.prompt(), exported.as_str()] {
        for hidden in ["Hidden promise", "Hidden payoff", "Notebook promise"] {
            assert!(!text.contains(hidden));
        }
    }
    Ok(())
}

#[test]
fn choice_consequences_require_an_incoming_choice_and_payoff() -> Result<()> {
    use qt_novel::ChoiceConsequences;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (_, graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let entry = graph.entry.as_ref().unwrap();
    let plan = ThreadPlan {
        title: "A costly choice".into(),
        payoff: "The crossing".into(),
        consequences: Some(ChoiceConsequences {
            immediate: "Lose supplies".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let board = reader.story_threads(root, &route)?;
    assert!(board.incoming.is_none());
    assert!(
        reader
            .save_thread(root, &route, &board, ThreadAction::Open(plan.clone()))
            .is_err()
    );
    route.follow(&graph.choices[entry][0]);
    let board = reader.story_threads(root, &route)?;
    let incoming = board.incoming.as_ref().unwrap();
    assert_eq!(incoming.from, *entry);
    assert_eq!(incoming.label, "Hurry");
    assert_eq!(incoming.to, graph.choices[entry][0].to);
    let mut invalid = plan.clone();
    invalid.payoff.clear();
    assert!(
        reader
            .save_thread(root, &route, &board, ThreadAction::Open(invalid))
            .is_err()
    );
    let mut invalid = plan.clone();
    invalid.consequences = Some(ChoiceConsequences::default());
    assert!(
        reader
            .save_thread(root, &route, &board, ThreadAction::Open(invalid))
            .is_err()
    );
    let saved = reader.save_thread(root, &route, &board, ThreadAction::Open(plan))?;
    assert_eq!(saved.threads[0].incoming.as_ref().unwrap().label, "Hurry");
    assert_eq!(saved.unresolved_payoffs(), 0);
    let bridge = graph.choices[entry][0].to.clone();
    route.follow(&graph.choices[&bridge][1]);
    assert_eq!(reader.story_threads(root, &route)?.unresolved_payoffs(), 1);
    Ok(())
}

#[test]
fn converging_choices_and_loops_do_not_share_payoffs() -> Result<()> {
    use qt_novel::ChoiceConsequences;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (_, graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let entry = graph.entry.as_ref().unwrap();
    let bridge = graph.choices[entry][0].to.clone();
    let mut hurry = reader.route().unwrap();
    let mut prepare = hurry.clone();
    hurry.follow(&graph.choices[entry][0]);
    prepare.follow(&graph.choices[entry][1]);
    let board = reader.story_threads(root, &hurry)?;
    let saved = reader.save_thread(
        root,
        &hurry,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "Lost supplies".into(),
            payoff: "Home".into(),
            consequences: Some(ChoiceConsequences {
                emotional: "Regret".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    assert!(reader.story_threads(root, &prepare)?.threads.is_empty());
    let id = saved.threads[0].id;
    hurry.follow(&graph.choices[&bridge][0]);
    hurry.follow(&graph.choices[entry][0]);
    let board = reader.story_threads(root, &hurry)?;
    assert!(board.threads[0].last < 4);
    let dormant = reader.save_thread(
        root,
        &hurry,
        &board,
        ThreadAction::Beat {
            id,
            state: ThreadState::Dormant,
            note: "Hold".into(),
        },
    )?;
    assert!(dormant.threads[0].last > dormant.threads[0].opened);
    hurry.follow(&graph.choices[&bridge][1]);
    let ending = reader.story_threads(root, &hurry)?;
    assert_eq!(ending.unresolved_payoffs(), 1);
    let resolved = reader.save_thread(
        root,
        &hurry,
        &ending,
        ThreadAction::Beat {
            id,
            state: ThreadState::Resolved,
            note: "Recovered".into(),
        },
    )?;
    assert_eq!(resolved.unresolved_payoffs(), 0);
    prepare.follow(&graph.choices[&bridge][1]);
    assert_eq!(
        reader.story_threads(root, &prepare)?.unresolved_payoffs(),
        0
    );
    Ok(())
}

#[test]
fn consequences_restore_privately_and_stale_sources_do_not_count() -> Result<()> {
    use qt_novel::ChoiceConsequences;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (book, graph) = setup(root)?;
    let reader = Reader::load(root)?;
    let entry = graph.entry.as_ref().unwrap();
    let bridge = graph.choices[entry][0].to.clone();
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[entry][0]);
    let board = reader.story_threads(root, &route)?;
    reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "PRIVATE consequence".into(),
            payoff: "Home".into(),
            consequences: Some(ChoiceConsequences {
                thematic: "PRIVATE theme".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    let snapshot = book.create_snapshot(root, "consequences")?;
    let alternate = book.create_alternate(root, "fork")?;
    let fork = root.join(".qt/alternates").join(alternate.id);
    assert!(fork.join(FILE).exists());
    let out = tempfile::tempdir()?;
    qt_novel::export_reader_package(root, entry, &out.path().join("reader"))?;
    let exported = fs::read_to_string(out.path().join("reader/reader-package.json"))?;
    assert!(!exported.contains("PRIVATE"));
    fs::write(root.join(book.scenes[0].path()), "Changed entry")?;
    let fresh = Reader::load(root)?;
    let mut changed = fresh.route().unwrap();
    changed.follow(&graph.choices[entry][0]);
    changed.follow(&graph.choices[&bridge][1]);
    let stale = fresh.story_threads(root, &changed)?;
    assert!(stale.threads[0].stale);
    assert_eq!(stale.unresolved_payoffs(), 0);
    Book::restore_snapshot(root, &snapshot.id)?;
    let restored = Reader::load(root)?;
    let mut path = restored.route().unwrap();
    path.follow(&graph.choices[entry][0]);
    path.follow(&graph.choices[&bridge][1]);
    assert_eq!(restored.story_threads(root, &path)?.unresolved_payoffs(), 1);
    Ok(())
}

#[test]
fn changed_choice_rules_invalidate_payoff_and_expose_current_effects_only() -> Result<()> {
    use qt_novel::ChoiceConsequences;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let (_, mut graph) = setup(root)?;
    let entry = graph.entry.as_ref().unwrap().clone();
    let bridge = graph.choices[&entry][0].to.clone();
    graph.choices.get_mut(&entry).unwrap()[0]
        .rules
        .grant
        .insert("map".into());
    graph.save(root)?;
    let reader = std::sync::Arc::new(Reader::load(root)?);
    let mut route = reader.route().unwrap();
    route.follow(&graph.choices[&entry][0]);
    let board = reader.story_threads(root, &route)?;
    assert!(
        board
            .incoming
            .as_ref()
            .unwrap()
            .effects
            .iter()
            .any(|e| e.contains("map"))
    );
    let saved = reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "PRIVATE promise".into(),
            payoff: "PRIVATE payoff".into(),
            consequences: Some(ChoiceConsequences {
                delayed: "PRIVATE consequence".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    let turn = reader.prepare_model_turn(root, &route)?;
    assert!(!turn.prompt().to_string().contains("PRIVATE"));
    let id = saved.threads[0].id;
    reader.save_thread(
        root,
        &route,
        &saved,
        ThreadAction::Beat {
            id,
            state: ThreadState::Resolved,
            note: "Paid".into(),
        },
    )?;
    route.follow(&graph.choices[&bridge][1]);
    assert_eq!(reader.story_threads(root, &route)?.unresolved_payoffs(), 0);
    graph.choices.get_mut(&entry).unwrap()[0]
        .rules
        .grant
        .clear();
    graph.choices.get_mut(&entry).unwrap()[0]
        .rules
        .grant
        .insert("compass".into());
    graph.save(root)?;
    let fresh = Reader::load(root)?;
    let mut changed = fresh.route().unwrap();
    changed.follow(&graph.choices[&entry][0]);
    let board = fresh.story_threads(root, &changed)?;
    assert!(
        board
            .incoming
            .as_ref()
            .unwrap()
            .effects
            .iter()
            .any(|e| e.contains("compass"))
    );
    assert!(board.threads[0].stale);
    changed.follow(&graph.choices[&bridge][1]);
    assert_eq!(fresh.story_threads(root, &changed)?.unresolved_payoffs(), 0);
    Ok(())
}
