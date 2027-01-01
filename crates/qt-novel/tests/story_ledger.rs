use anyhow::Result;
use qt_novel::{
    Book,
    story_context::{Options, Request},
    story_ledger::{self as ledger, Audience, Change, Status},
    writer_profile::digest,
};
use std::{fs, path::Path};

fn setup(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "Tides")?;
    book.add_scene(root, "Arrival")?;
    book.add_scene(root, "Reveal")?;
    for (i, scene) in book.scenes.iter_mut().enumerate() {
        scene.day = [2, 7, 3][i];
        fs::write(root.join(scene.path()), format!("🌊 Evidence {i}."))?;
    }
    book.save(root)?;
    Ok(book)
}
fn proposal(book: &Book, i: usize, audience: Audience, value: &str) -> Change {
    Change {
        scene: book.scenes[i].id.clone(),
        day: book.scenes[i].day,
        span: [2, 10],
        revision: digest(&format!("🌊 Evidence {i}.")),
        property: "Key holder".into(),
        value: value.into(),
        audience,
        reveal: book.scenes[i].id.clone(),
    }
}

#[test]
fn disclosures_and_chronology_are_independent_and_previews_are_pinned() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let mut review = ledger::open(root, &book)?;
    assert!(!root.join(ledger::FILE).exists());
    let mut req = Request {
        options: Options {
            facts: true,
            ..Default::default()
        },
        path: book.scenes[1].path(),
        prose: book.scenes[1].read(root)?,
        span: None,
        context_window: 10000,
        output_reserve: 900,
    };
    for (audience, value) in [
        (Audience::Reader, "READER-ONLY"),
        (Audience::Character("Ada".into()), "ADA-ONLY"),
        (Audience::Narrator("Kit".into()), "NARRATOR-ONLY"),
        (Audience::Author, "PRIVATE-PLAN"),
        (Audience::World, "REAL-KEY"),
    ] {
        let mut c = proposal(&book, 0, audience.clone(), value);
        c.reveal = book.scenes[1].id.clone();
        review = review.stage(root, &book, c, "Evidence")?;
        let id = review.revision();
        assert!(ledger::state_at(root, &book, &audience, 3, 9)?.is_empty());
        let saved = review.decide(root, &book, id, Status::Approved)?;
        assert_eq!(
            review.decide(root, &book, id, Status::Approved)?.revision(),
            saved.revision()
        );
        assert!(review.decide(root, &book, id, Status::Dismissed).is_err());
        review = saved;
        assert!(ledger::state_at(root, &book, &audience, 1, 9)?.is_empty());
        assert!(ledger::state_at(root, &book, &audience, 3, 1)?.is_empty());
        let state = ledger::state_at(root, &book, &audience, 2, 7)?;
        assert_eq!(state.len(), 1);
        assert_eq!(state[0].change.value, value);
    }
    let shown = req.preview(root)?;
    assert!(shown.prompt.contains("READER-ONLY"));
    let state = shown
        .sections
        .iter()
        .position(|s| s.text.contains("READER-ONLY"))
        .unwrap();
    let link = shown.expansion(state, 0).unwrap();
    let expanded = req.expand(root, &shown, &link)?;
    assert_eq!(expanded.sections.last().unwrap().text, "Evidence");
    req.verify(root, &expanded)?;
    for secret in ["PRIVATE-PLAN", "NARRATOR-ONLY", "ADA-ONLY", "REAL-KEY"] {
        assert!(!shown.prompt.contains(secret));
    }
    req.options.audience = Audience::Character("Ada".into());
    let character = req.preview(root)?;
    assert!(req.expand(root, &character, &link).is_err());
    assert!(character.prompt.contains("ADA-ONLY") && !character.prompt.contains("READER-ONLY"));
    for (scope, expected) in [
        (Audience::Author, "PRIVATE-PLAN"),
        (Audience::World, "REAL-KEY"),
        (Audience::Narrator("Kit".into()), "NARRATOR-ONLY"),
    ] {
        let mut restricted = req.clone();
        restricted.options.audience = scope.clone();
        if matches!(scope, Audience::Author | Audience::World) {
            assert!(restricted.preview(root).is_err());
            restricted.options.task = qt_novel::story_context::Task::Plan;
        }
        let payload = restricted.preview(root)?.prompt;
        for value in [
            "PRIVATE-PLAN",
            "REAL-KEY",
            "NARRATOR-ONLY",
            "ADA-ONLY",
            "READER-ONLY",
        ] {
            assert_eq!(payload.contains(value), value == expected);
        }
    }
    req.options.audience = Audience::Reader;
    let review = review.stage(
        root,
        &book,
        proposal(&book, 1, Audience::Reader, "NEW-HOLDER"),
        "Evidence",
    )?;
    let review = review.decide(root, &book, review.revision(), Status::Approved)?;
    assert!(req.verify(root, &expanded).is_err());
    assert!(req.verify(root, &shown).is_err());
    assert!(req.preview(root)?.prompt.contains("NEW-HOLDER"));
    let flashback = ledger::state_at(root, &book, &Audience::Reader, 3, 3)?;
    assert_eq!(flashback[0].change.value, "READER-ONLY");
    assert_eq!(review.items().last().unwrap().proposal.previous, Some(1));
    Ok(())
}

#[test]
fn undo_replay_and_earlier_edits_invalidate_downstream_approvals() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let mut review = ledger::open(root, &book)?;
    for i in 0..3 {
        let mut c = proposal(&book, i, Audience::Reader, &format!("holder {i}"));
        c.day = i as i32;
        review = review.stage(root, &book, c, "Evidence")?;
        review = review.decide(root, &book, review.revision(), Status::Approved)?;
    }
    let dismissed = review.stage(
        root,
        &book,
        proposal(&book, 1, Audience::Reader, "speculative"),
        "Evidence",
    )?;
    let dismissed = dismissed.decide(root, &book, 7, Status::Dismissed)?;
    assert_eq!(
        ledger::state_at(root, &book, &Audience::Reader, 3, 10)?[0]
            .change
            .value,
        "holder 2"
    );
    let undone = dismissed.decide(root, &book, 3, Status::Pending)?;
    assert!(undone.items()[2].stale);
    assert_eq!(
        ledger::state_at(root, &book, &Audience::Reader, 3, 10)?[0]
            .change
            .value,
        "holder 0"
    );
    let approved = undone.decide(root, &book, 3, Status::Approved)?;
    assert!(!approved.items()[2].stale);
    fs::write(root.join(book.scenes[0].path()), "Replacement")?;
    let changed = ledger::open(root, &book)?;
    assert!(changed.items()[..3].iter().all(|i| i.stale));
    assert!(ledger::state_at(root, &book, &Audience::Reader, 3, 10)?.is_empty());
    let pending = changed.decide(root, &book, 1, Status::Pending)?;
    assert!(pending.decide(root, &book, 1, Status::Approved).is_err());
    Ok(())
}

#[test]
fn competing_pending_values_require_review_after_out_of_order_decision() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let first = ledger::open(root, &book)?.stage(
        root,
        &book,
        proposal(&book, 0, Audience::Reader, "First"),
        "Evidence",
    )?;
    let both = first.stage(
        root,
        &book,
        proposal(&book, 0, Audience::Reader, "Second"),
        "Evidence",
    )?;
    let approved = both.decide(root, &book, 2, Status::Approved)?;
    assert!(approved.decide(root, &book, 1, Status::Approved).is_err());
    assert_eq!(approved.inspect(1, 2)[0].proposal.change.value, "Second");
    Ok(())
}

fn history_book(root: &Path, project: bool) -> Result<Book> {
    if project {
        fs::write(root.join("draft.md"), "🌊 Evidence 0.")?;
        Book::start_project(
            root,
            Some(("draft.md".into(), "Opening".into(), "One".into())),
        )
    } else {
        setup(root)
    }
}

#[test]
fn approved_state_follows_its_snapshot_and_forks_by_root() -> Result<()> {
    for project in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let book = history_book(root, project)?;
        let pending = ledger::open(root, &book)?.stage(
            root,
            &book,
            proposal(&book, 0, Audience::Reader, "Ada"),
            "Evidence",
        )?;
        let approved = pending.decide(root, &book, 1, Status::Approved)?;
        let snapshot = book.create_snapshot(root, "Approved")?;
        let fork = book.create_alternate(root, "Variation")?;
        let alternate = root.join(".qt/alternates").join(fork.id);
        assert_eq!(
            ledger::state_at(&alternate, &book, &Audience::Reader, 1, 10)?[0]
                .change
                .value,
            "Ada"
        );
        assert!(
            approved
                .decide(&alternate, &book, 1, Status::Pending)
                .is_err()
        );
        ledger::open(&alternate, &book)?.decide(&alternate, &book, 1, Status::Pending)?;
        assert!(ledger::state_at(&alternate, &book, &Audience::Reader, 1, 10)?.is_empty());
        assert_eq!(
            ledger::state_at(root, &book, &Audience::Reader, 1, 10)?.len(),
            1
        );
        approved.decide(root, &book, 1, Status::Pending)?;
        fs::write(root.join(book.scenes[0].path()), "Different passage")?;
        Book::restore_snapshot(root, &snapshot.id)?;
        assert_eq!(
            ledger::state_at(root, &book, &Audience::Reader, 1, 10)?[0]
                .change
                .value,
            "Ada"
        );
        assert_eq!(ledger::open(root, &book)?.revision(), 2);
        // A pre-ledger snapshot cannot inherit later knowledge. Its recovery
        // copy must still resolve the approved evidence against its own prose.
        let history = root.join(".qt/snapshots");
        fs::remove_dir_all(history.join(&snapshot.id).join(".qt/novelist"))?;
        let before = Book::list_snapshots(root)?;
        Book::restore_snapshot(root, &snapshot.id)?;
        assert_eq!(ledger::open(root, &book)?.revision(), 0);
        let recovery = Book::list_snapshots(root)?
            .into_iter()
            .find(|s| !before.iter().any(|old| old.id == s.id))
            .expect("legacy restore must retain a recovery copy");
        assert_eq!(recovery.label, "before-restore");
        assert_eq!(
            ledger::state_at(&history.join(recovery.id), &book, &Audience::Reader, 1, 10)?[0]
                .change
                .value,
            "Ada"
        );
        assert!(ledger::state_at(&alternate, &book, &Audience::Reader, 1, 10)?.is_empty());
    }
    Ok(())
}

#[test]
fn interrupted_restore_recovers_approved_state_and_missing_prose() -> Result<()> {
    for project in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let book = history_book(root, project)?;
        let staged = ledger::open(root, &book)?.stage(
            root,
            &book,
            proposal(&book, 0, Audience::Reader, "Ada"),
            "Evidence",
        )?;
        staged.decide(root, &book, 1, Status::Approved)?;
        let original = serde_json::to_vec(&book)?;
        fs::write(root.join("novel.json"), &original)?;
        let backup = book.create_snapshot(root, "before-restore")?;
        fs::write(root.join("novel.json"), serde_json::to_vec_pretty(&book)?)?;
        fs::write(root.join(".qt/restore-pending"), backup.id)?;
        fs::remove_file(root.join(book.scenes[0].path()))?;
        fs::remove_file(root.join(ledger::FILE))?;
        Book::recover_interrupted_restore(root)?;
        assert!(Book::pending_restore(root)?.is_none());
        assert_eq!(fs::read(root.join("novel.json"))?, original);
        assert_eq!(book.scenes[0].read(root)?, "🌊 Evidence 0.");
        assert_eq!(
            ledger::state_at(root, &book, &Audience::Reader, 1, book.scenes[0].day)?[0]
                .change
                .value,
            "Ada"
        );
    }
    Ok(())
}

#[test]
fn notebook_pins_validate_at_stage_approval_and_send_and_invalidate_successors() -> Result<()> {
    use ledger::Reference;
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let path = root.join("story/notes.json");
    fs::create_dir_all(path.parent().unwrap())?;
    let mut data = json!({
        "entities":[
            {"id":"a","name":"Ada","kind":"character","description":"PRIVATE-PLAN"},
            {"id":"b","name":"Kit","kind":"character"},
            {"id":"k","name":"Key","kind":"object"}
        ],
        "notes":[
            {"id":"notice","kind":"fact","state":"approved","claim":"ADA-FACT","sources":[{"scene":"scene-001"}],"known_by":[{"character_id":"a","scene":"scene-001"}]},
            {"id":"other","kind":"fact","state":"approved","claim":"NAMESAKE-FACT","sources":[{"scene":"scene-001"}],"known_by":[{"character":"a","scene":"scene-001"}]}
        ],
        "relationships":[
            {"from":"a","label":"SECRET-LINK","to":"b","state":"approved"},
            {"from":"b","label":"guess","to":"k","state":"proposed"},
            {"from":"b","label":"missing","to":"unknown","state":"approved"}
        ]
    });
    let save = |v: &serde_json::Value| fs::write(&path, v.to_string());
    save(&data)?;
    let initial = ledger::open(root, &book)?;
    assert_eq!(initial.references().count(), 4);
    let link = initial
        .references()
        .find(|r| matches!(r, Reference::Relationship { .. }))
        .unwrap()
        .clone();
    for id in ["Ada", "a", "@k", "@missing"] {
        assert!(
            initial
                .stage(
                    root,
                    &book,
                    proposal(&book, 0, Audience::Character(id.into()), "x"),
                    "Evidence"
                )
                .is_err()
        );
    }
    let c = proposal(&book, 0, Audience::Reader, "one");
    let stage =
        || initial.stage_with_reference(root, &book, c.clone(), "Evidence", Some(link.clone()));
    let mut changed = data.clone();
    changed["entities"][1]["name"] = json!("New Kit");
    save(&changed)?;
    assert!(stage().is_err());
    save(&data)?;
    let pending = stage()?;
    save(&changed)?;
    assert!(pending.decide(root, &book, 1, Status::Approved).is_err());
    save(&data)?;
    let approved = pending.decide(root, &book, 1, Status::Approved)?;
    let audience_state = ledger::state_at(root, &book, &Audience::Reader, 1, 2)?;
    let serialized = serde_json::to_string(&audience_state)?;
    assert!(serialized.contains("one"));
    for private in [
        "SECRET-LINK",
        "PRIVATE-PLAN",
        "notes.json",
        "pins",
        "reveal_revision",
    ] {
        assert!(!serialized.contains(private));
    }
    assert_eq!(
        approved.items()[0].proposal.references().next(),
        Some(&link)
    );
    let next = approved.stage(
        root,
        &book,
        proposal(&book, 1, Audience::Reader, "two"),
        "Evidence",
    )?;
    let next = next.decide(root, &book, 3, Status::Approved)?;
    let cast = next.stage(
        root,
        &book,
        proposal(&book, 0, Audience::Character("@a".into()), "private"),
        "Evidence",
    )?;
    cast.decide(root, &book, 5, Status::Approved)?;
    data["entities"][2]["name"] = json!("Unrelated");
    save(&data)?;
    assert!(
        ledger::open(root, &book)?
            .items()
            .iter()
            .all(|item| !item.stale)
    );
    let req = Request {
        options: Options {
            facts: true,
            ..Default::default()
        },
        path: book.scenes[1].path(),
        prose: book.scenes[1].read(root)?,
        span: None,
        context_window: 10000,
        output_reserve: 900,
    };
    let shown = req.preview(root)?;
    let mut character = req.clone();
    character.options.audience = Audience::Character("@a".into());
    let scoped = character.preview(root)?.prompt;
    assert!(scoped.contains("Key holder = private") && scoped.contains("ADA-FACT"));
    assert!(!scoped.contains("NAMESAKE-FACT"));
    assert!(shown.prompt.contains("Key holder = two"));
    assert!(!shown.prompt.contains("SECRET-LINK") && !shown.prompt.contains("PRIVATE-PLAN"));
    save(&changed)?;
    assert!(req.verify(root, &shown).is_err());
    assert!(!req.preview(root)?.prompt.contains("Key holder"));
    let review = ledger::open(root, &book)?;
    assert_eq!(
        review
            .items()
            .iter()
            .map(|item| item.stale)
            .collect::<Vec<_>>(),
        [true, true, false]
    );
    data["relationships"][0]["state"] = json!("rejected");
    save(&data)?;
    assert!(ledger::open(root, &book)?.items()[0].stale);
    data["entities"][0]["name"] = json!("New Ada");
    save(&data)?;
    assert!(ledger::open(root, &book)?.items()[2].stale);
    Ok(())
}

#[test]
fn reader_library_tracks_ancestry_and_reveal_without_sending_decisions() -> Result<()> {
    use qt_novel::memory_library::{self as library, Anchor, Entry, Kind, Library};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let notes = root.join("story/notes.json");
    fs::create_dir_all(notes.parent().unwrap())?;
    let raw = r#"{"entities":[{"id":"a","name":"A","kind":"character"},{"id":"b","name":"B","kind":"character"}],"relationships":[{"from":"a","to":"b","label":"SECRET","state":"approved"}]}"#;
    fs::write(&notes, raw)?;
    let initial = ledger::open(root, &book)?;
    let relationship = initial
        .references()
        .find(|r| matches!(r, ledger::Reference::Relationship { .. }))
        .unwrap()
        .clone();
    let mut c = proposal(&book, 0, Audience::Reader, "PRIVATE-VALUE");
    c.reveal = book.scenes[1].id.clone();
    let first = initial
        .stage_with_reference(root, &book, c, "Evidence", Some(relationship))?
        .decide(root, &book, 1, Status::Approved)?;
    let current = first
        .stage(
            root,
            &book,
            proposal(&book, 1, Audience::Reader, "SECOND-VALUE"),
            "Evidence",
        )?
        .decide(root, &book, 3, Status::Approved)?;
    let decisions = ledger::Decisions::load(root, &book)?;
    let reference = decisions.choices().last().unwrap().reference.clone();
    let scene = &book.scenes[0];
    let anchor = Anchor {
        scene: scene.id.clone(),
        digest: digest(&scene.read(root)?),
        span: None,
    };
    let summary = Entry {
        kind: Kind::Scene,
        label: "opening".into(),
        text: "DERIVED".into(),
        sources: vec![anchor.clone()],
        decisions: vec![reference.clone()],
        reveal: String::new(),
    };
    let example = Entry {
        kind: Kind::Example,
        label: "sample".into(),
        text: "Evidence".into(),
        sources: vec![Anchor {
            span: Some([2, 10]),
            ..anchor
        }],
        ..summary.clone()
    };
    let legacy = Entry {
        decisions: vec![],
        text: "LEGACY".into(),
        ..summary.clone()
    };
    let mut draft = Library {
        entries: vec![legacy, summary, example],
        ..Default::default()
    };
    draft.entries[1].reveal = scene.id.clone();
    assert!(library::save(root, &Library::default(), draft.clone()).is_err());
    draft.entries[1].reveal.clear();
    fs::write(&notes, raw.replace("approved", "rejected"))?;
    assert!(library::save(root, &Library::default(), draft.clone()).is_err());
    fs::write(&notes, raw)?;
    let saved = library::save(root, &Library::default(), draft)?;
    let request = |i: usize| Request {
        options: Options {
            summaries: true,
            examples: true,
            ..Default::default()
        },
        path: book.scenes[i].path(),
        prose: book.scenes[i].read(root).unwrap(),
        span: None,
        context_window: 10000,
        output_reserve: 900,
    };
    let early = request(0).preview(root)?;
    assert!(!early.prompt.contains("DERIVED") && !early.prompt.contains("Example ·"));
    assert!(!early.depends_on(Path::new(ledger::FILE)));
    let req = request(1);
    let shown = req.preview(root)?;
    assert!(shown.prompt.contains("DERIVED") && shown.prompt.contains("Example ·"));
    let example = shown
        .sections
        .iter()
        .position(|s| s.kind.starts_with("Example ·"))
        .unwrap();
    let expanded = req.expand(root, &shown, &shown.expansion(example, 0).unwrap())?;
    assert_eq!(expanded.sections.last().unwrap().text, " 0.");
    let summary = expanded
        .sections
        .iter()
        .position(|s| s.text.contains("DERIVED"))
        .unwrap();
    let both = req.expand(root, &expanded, &expanded.expansion(summary, 0).unwrap())?;
    req.verify(root, &both)?;
    assert_eq!(both.sections.last().unwrap().text, "🌊 Evidence 0.");
    for hidden in [
        "SECRET",
        "PRIVATE-VALUE",
        "SECOND-VALUE",
        &reference.revision,
    ] {
        assert!(!shown.prompt.contains(hidden));
    }
    for path in [
        scene.path(),
        book.scenes[1].path(),
        "story/notes.json".into(),
        ledger::FILE.into(),
    ] {
        assert!(shown.depends_on(&path));
    }
    assert!(!request(2).preview(root)?.prompt.contains("DERIVED")); // flashback
    let snapshot = book.create_snapshot(root, "reader library")?;
    fs::write(&notes, raw.replace("SECRET", "changed"))?;
    assert!(req.verify(root, &shown).is_err());
    assert_eq!(library::eligible(&saved, root, &book, 1)?.len(), 1);
    fs::write(&notes, raw)?;
    let undone = current.decide(root, &book, 1, Status::Pending)?;
    assert!(!req.preview(root)?.prompt.contains("DERIVED"));
    undone.decide(root, &book, 1, Status::Approved)?;
    assert_eq!(library::eligible(&saved, root, &book, 1)?.len(), 1);
    let now = ledger::Decisions::load(root, &book)?;
    let mut replacement = saved.entries[1].clone();
    replacement.text = "NEW SUMMARY".into();
    replacement.decisions.clear();
    assert!(library::revise(root, &book, &saved, 1, replacement.clone()).is_err());
    replacement.decisions = vec![now.choices().next().unwrap().reference.clone()];
    assert!(
        library::revise(root, &book, &saved, 1, replacement.clone()).is_err(),
        "earlier day"
    );
    replacement.decisions = vec![now.choices().last().unwrap().reference.clone()];
    let revised = library::revise(root, &book, &saved, 1, replacement)?;
    assert_eq!(revised.history[0].entry, saved.entries[1]);
    let prompt = req.preview(root)?.prompt;
    assert!(prompt.contains("NEW SUMMARY") && !prompt.contains("DERIVED"));
    assert!(!request(0).preview(root)?.prompt.contains("NEW SUMMARY"));
    assert!(!request(2).preview(root)?.prompt.contains("NEW SUMMARY"));
    Book::restore_snapshot(root, &snapshot.id)?;
    assert_eq!(library::load(root)?, saved);
    assert_eq!(req.preview(root)?, shown);
    let path = root.join(ledger::FILE);
    let divergent = fs::read_to_string(&path)?.replace("PRIVATE-VALUE", "DIFFERENT");
    fs::write(path, divergent)?;
    assert_eq!(library::eligible(&saved, root, &book, 1)?.len(), 1);
    assert!(req.preview(root)?.prompt.contains("LEGACY"));
    let mut forged = saved.entries[1].clone();
    forged.decisions = vec![
        ledger::Decisions::load(root, &book)?
            .choices()
            .last()
            .unwrap()
            .reference
            .clone(),
    ];
    assert!(
        library::revise(root, &book, &saved, 1, forged).is_err(),
        "same ID in divergent history"
    );
    assert_eq!(library::load(root)?, saved);
    Ok(())
}

#[test]
fn compare_saved_passages_pins_both_versions_and_stages_once() -> Result<()> {
    for linked in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let before = "🌊 Same.\r\nOld line.\r\nUnchanged.\r\nBefore.\r\nDeleted.\r\n";
        let after = "🌊 Same.\r\nNew 雪.\r\nUnchanged.\r\nSpeculation.\r\n";
        let book = if linked {
            fs::write(root.join("entry.md"), before)?;
            Book::start_project(
                root,
                Some(("entry.md".into(), "Intro".into(), "One".into())),
            )?
        } else {
            setup(root)?
        };
        let scene = &book.scenes[0];
        let path = root.join(scene.path());
        fs::write(&path, before)?;
        let version = book.create_snapshot(root, "Original")?;
        let saved_path = root
            .join(".qt/snapshots")
            .join(&version.id)
            .join(scene.path());
        assert!(
            ledger::Comparison::load(root, &book, &version, &scene.id)?
                .passages()
                .is_empty()
        );
        fs::write(&path, after)?;
        let review = ledger::open(root, &book)?;
        let compare = ledger::Comparison::load(root, &book, &version, &scene.id)?;
        let passages = compare.passages();
        assert_eq!(passages.len(), 3);
        assert_eq!(passages[0].before, "Old line.");
        assert_eq!(passages[0].after, "New 雪.");
        assert_eq!(passages[0].span, [9, 15]);
        assert!(compare.draft(2).is_err());
        assert!(!root.join(ledger::FILE).exists());
        let mut first = compare.draft(0)?;
        first.property = "Location".into();
        first.value = "valley".into();
        first.audience = Audience::Reader;
        let mut second = compare.draft(1)?;
        second.property = "Speculation".into();
        second.value = "unverified".into();
        let batch = vec![(first.clone(), None), (second.clone(), None)];
        let stage = || review.stage_passages(root, &book, &compare, batch.clone());
        let mut conflicting = batch.clone();
        conflicting[1].0.property = first.property.clone();
        conflicting[1].0.audience = first.audience.clone();
        assert!(
            review
                .stage_passages(root, &book, &compare, conflicting)
                .is_err()
        );
        let mut bad = batch.clone();
        bad[1].0.property.clear();
        assert!(review.stage_passages(root, &book, &compare, bad).is_err());
        let mut forged = batch.clone();
        forged[1].0.span = [0, 2];
        assert!(
            review
                .stage_passages(root, &book, &compare, forged)
                .is_err()
        );
        assert!(
            review
                .stage_passages(root, &book, &compare, vec![])
                .is_err()
        );
        fs::write(&path, "Drift")?;
        assert!(stage().is_err());
        fs::write(&path, after)?;
        fs::write(&saved_path, "Drift")?;
        assert!(stage().is_err());
        assert!(!root.join(ledger::FILE).exists());
        fs::write(&saved_path, before)?;
        let pending = stage()?;
        assert_eq!(pending.revision(), 2);
        assert_eq!(stage()?.revision(), 2);
        assert!(
            pending
                .stage_passages(root, &book, &compare, batch.clone())
                .is_err()
        );
        assert_eq!(
            pending.items()[0].proposal.compared_version(),
            Some(&version)
        );
        fs::write(&saved_path, "Drift again")?;
        assert!(pending.decide(root, &book, 1, Status::Approved).is_err());
        fs::write(&saved_path, before)?;
        let approved = pending.decide(root, &book, 1, Status::Approved)?;
        let complete = approved.decide(root, &book, 2, Status::Dismissed)?;
        assert_eq!(complete.inspect(1, i32::MAX).len(), 1);
        assert_eq!(
            complete.inspect(1, i32::MAX)[0].proposal.change.value,
            "valley"
        );
        assert_eq!(fs::read_to_string(&path)?, after);
        assert_eq!(fs::read_to_string(&saved_path)?, before);
        assert!(!fs::read_to_string(root.join(ledger::FILE))?.contains("Old line."));
    }
    Ok(())
}

#[test]
fn revision_impact_reports_direct_and_decision_source_drift_independently() -> Result<()> {
    use ledger::{Decisions, Status};
    use qt_novel::memory_library::{self, Anchor, Entry, Kind, Library};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let review = ledger::open(root, &book)?
        .stage(
            root,
            &book,
            proposal(&book, 0, Audience::Reader, "known"),
            "Evidence",
        )?
        .decide(root, &book, 1, Status::Approved)?;
    let decision = Decisions::load(root, &book)?
        .choices()
        .next()
        .unwrap()
        .reference
        .clone();
    let first = book.scenes[0].read(root)?;
    let second = book.scenes[1].read(root)?;
    let entry = |label: &str, index: usize, content: &str, decisions| Entry {
        decisions,
        kind: Kind::Chapter,
        label: label.into(),
        text: "Summary".into(),
        sources: vec![Anchor {
            scene: book.scenes[index].id.clone(),
            digest: digest(content),
            span: None,
        }],
        reveal: String::new(),
    };
    memory_library::save(
        root,
        &Library::default(),
        Library {
            entries: vec![
                entry("direct", 0, &first, vec![]),
                entry("both", 0, &first, vec![decision]),
                entry("unrelated", 1, &second, vec![]),
            ],
            ..Default::default()
        },
    )?;
    let source = root.join(book.scenes[0].path());
    fs::write(&source, "Changed source")?;
    let (_, audit) = review.compare_revisions(root, &book, 0, 2)?;
    assert_eq!(audit.affected.len(), 2);
    assert_eq!(audit.affected[0].label, "direct");
    assert!(audit.affected[0].invalid.is_empty());
    assert_eq!(
        audit.affected[0].invalid_sources,
        [book.scenes[0].id.clone()]
    );
    assert_eq!(audit.affected[1].label, "both");
    assert_eq!(audit.affected[1].invalid, [1]);
    assert_eq!(
        audit.affected[1].invalid_sources,
        [book.scenes[0].id.clone()]
    );
    fs::remove_file(&source)?;
    let (_, missing) = review.compare_revisions(root, &book, 0, 2)?;
    assert_eq!(
        missing.affected[0].invalid_sources,
        [book.scenes[0].id.clone()]
    );
    fs::write(&source, first)?;
    assert!(
        review
            .compare_revisions(root, &book, 0, 2)?
            .1
            .affected
            .is_empty()
    );
    Ok(())
}

#[test]
fn revision_comparison_separates_historical_decisions_from_live_cross_scene_impact() -> Result<()> {
    use ledger::{Decisions, Drift, Status::*};
    use qt_novel::memory_library::{self, Anchor, Entry, Kind, Library};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let mut review = ledger::open(root, &book)?;
    for (index, value) in ["first", "second", "unrelated"].into_iter().enumerate() {
        let mut c = proposal(&book, index, Audience::Reader, value);
        if index == 2 {
            c.property = "Location".into();
        }
        review = review.stage(root, &book, c, "Evidence")?;
        review = review.decide(root, &book, review.revision(), Approved)?;
    }
    let decisions = Decisions::load(root, &book)?;
    let entries = decisions
        .choices()
        .skip(1)
        .map(|decision| Entry {
            decisions: vec![decision.reference.clone()],
            label: decision.property.clone(),
            text: "Derived".into(),
            kind: Kind::Chapter,
            sources: vec![Anchor {
                scene: book.scenes[2].id.clone(),
                digest: digest("🌊 Evidence 2."),
                span: None,
            }],
            reveal: String::new(),
        })
        .collect();
    memory_library::save(
        root,
        &Library::default(),
        Library {
            entries,
            ..Default::default()
        },
    )?;
    let undone = review.decide(root, &book, 1, Pending)?;
    assert!(review.compare_revisions(root, &book, 1, 4).is_err());
    let dismissed = undone.decide(root, &book, 1, Dismissed)?;
    let (_, audit) = dismissed.compare_revisions(root, &book, 6, 8)?;
    assert_eq!(
        audit
            .events
            .iter()
            .map(|e| (e.revision, e.proposal, e.before, e.after))
            .collect::<Vec<_>>(),
        [
            (7, 1, Some(Approved), Pending),
            (8, 1, Some(Pending), Dismissed)
        ]
    );
    assert_eq!(audit.affected.len(), 1);
    assert_eq!(audit.affected[0].invalid, [3]);
    let restored = dismissed
        .decide(root, &book, 1, Pending)?
        .decide(root, &book, 1, Approved)?;
    let (fresh, audit) = restored.compare_revisions(root, &book, 6, 10)?;
    assert!(!fresh.items()[1].stale);
    assert_eq!(audit.events.len(), 4);
    assert_eq!(audit.affected.len(), 1); // reapproval cannot revive the old dependency fingerprint
    let ledger_path = root.join(ledger::FILE);
    let saved = fs::read(&ledger_path)?;
    fs::write(root.join(book.scenes[0].path()), "A different opening.")?;
    let (now, audit) = restored.compare_revisions(root, &book, 1, 4)?;
    assert_eq!(audit.events.len(), 3);
    assert_eq!(audit.events[0].before, Some(Pending));
    assert_eq!(audit.events[0].after, Approved);
    assert_eq!(audit.events[1].before, None);
    assert_eq!(audit.events[2].after, Approved);
    assert_eq!(now.items()[0].drift, [Drift::Source]);
    assert_eq!(
        now.items()[1].drift,
        [Drift::Predecessor {
            expected: Some(1),
            current: None
        }]
    );
    assert!(!now.items()[2].stale);
    assert_eq!(audit.affected[0].scenes, [book.scenes[2].id.clone()]);
    assert_eq!(now.inspect(3, 10).len(), 1);
    assert!(now.compare_revisions(root, &book, 1, 1).is_err());
    assert!(now.compare_revisions(root, &book, 0, 11).is_err());
    assert_eq!(saved, fs::read(&ledger_path)?);
    Ok(())
}

#[test]
fn thread_links_require_exact_revealed_decisions_and_follow_undo() -> Result<()> {
    use qt_novel::{Reader, ReaderPage, ThreadAction, ThreadPlan, ThreadState};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let mut change = proposal(&book, 0, Audience::Reader, "Ada");
    change.reveal = book.scenes[1].id.clone();
    let approved = ledger::open(root, &book)?
        .stage(root, &book, change, "Evidence")?
        .decide(root, &book, 1, Status::Approved)?;
    let reader = Reader::load(root)?;
    let mut route = reader.route().unwrap();
    let first = reader.story_threads_with_decisions(root, &route)?;
    assert!(first.decisions.is_empty());
    let link = ledger::Decisions::load(root, &book)?
        .choices()
        .next()
        .unwrap()
        .reference
        .clone();
    let open = |r| {
        ThreadAction::Open(ThreadPlan {
            title: "The missing key".into(),
            decision: Some(r),
            ..Default::default()
        })
    };
    assert!(
        reader
            .save_thread(root, &route, &first, open(link.clone()))
            .is_err()
    );
    let ReaderPage::Scene { choices, .. } = reader.page(route.current()) else {
        unreachable!()
    };
    route.follow(&choices[0]);
    let limited = reader.story_threads(root, &route)?;
    assert!(
        reader
            .save_thread(root, &route, &limited, open(link.clone()))
            .is_err()
    );
    let board = reader.story_threads_with_decisions(root, &route)?;
    assert_eq!(board.decisions[0].0, link);
    let mut forged = link.clone();
    forged.revision = "f".repeat(64);
    assert!(
        reader
            .save_thread(root, &route, &board, open(forged))
            .is_err()
    );
    let board = reader.save_thread(root, &route, &board, open(link))?;
    assert!(!board.threads[0].stale);
    let path = root.join(".qt/novelist/story-threads.json");
    let before = fs::read(&path)?;
    let source = root.join(book.scenes[0].path());
    let original = fs::read(&source)?;
    fs::write(&source, "New evidence")?;
    let updated = Reader::load(root)?;
    let mut new_route = updated.route().unwrap();
    new_route.follow(&choices[0]);
    let stale = updated.story_threads_with_decisions(root, &new_route)?;
    assert!(stale.threads[0].invalid_decision);
    assert_eq!(
        approved
            .compare_in_scope(root, &book, 0, 2, true)?
            .1
            .threads
            .unwrap()
            .len(),
        1
    );
    fs::write(source, original)?;
    let reverted = approved.decide(root, &book, 1, Status::Pending)?;
    let beat = || ThreadAction::Beat {
        id: 1,
        state: ThreadState::Resolved,
        note: "Found".into(),
    };
    assert!(reader.save_thread(root, &route, &board, beat()).is_err());
    let reapproved = reverted.decide(root, &book, 1, Status::Approved)?;
    let changed = reader.story_threads_with_decisions(root, &route)?;
    assert!(changed.threads[0].invalid_decision && changed.threads[0].stale);
    assert!(reader.save_thread(root, &route, &changed, beat()).is_err());
    assert!(
        reader
            .save_thread(root, &route, &changed, ThreadAction::Confirm { id: 1 })
            .is_err()
    );
    assert_eq!(fs::read(path)?, before);
    assert!(
        reapproved
            .compare_revisions(root, &book, 0, 4)?
            .1
            .threads
            .is_none()
    );
    let report = reapproved.compare_in_scope(root, &book, 0, 4, true)?.1;
    let affected = report.threads.unwrap();
    assert_eq!(affected.len(), 1);
    assert_eq!(affected[0].decision, 1);
    assert_eq!(affected[0].scene, book.scenes[1].id);
    let mut graph = qt_novel::StoryStructure::default();
    graph.set_entry(&book.scenes[0].id);
    graph.add_choice(&book.scenes[0].id, "Next", &book.scenes[1].id)?;
    graph.save(root)?;
    let branching = Reader::load(root)?;
    let mut branch = branching.route().unwrap();
    branch.follow(&graph.choices[&book.scenes[0].id][0]);
    let branch_board = branching.story_threads_with_decisions(root, &branch)?;
    assert!(branch_board.decisions.is_empty());
    assert!(
        branching
            .save_thread(
                root,
                &branch,
                &branch_board,
                open(changed.decisions[0].0.clone())
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn relink_preserves_history_and_never_confirms_changed_prose() -> Result<()> {
    use qt_novel::{Reader, ReaderPage, ThreadAction, ThreadPlan, ThreadState};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let approved = ledger::open(root, &book)?
        .stage(
            root,
            &book,
            proposal(&book, 0, Audience::Reader, "Ada"),
            "Evidence",
        )?
        .decide(root, &book, 1, Status::Approved)?;
    let reader = Reader::load(root)?;
    let route = reader.route().unwrap();
    let board = reader.story_threads_with_decisions(root, &route)?;
    let original = board.decisions[0].0.clone();
    let board = reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Open(ThreadPlan {
            title: "Key".into(),
            decision: Some(original.clone()),
            ..Default::default()
        }),
    )?;
    reader.save_thread(
        root,
        &route,
        &board,
        ThreadAction::Beat {
            id: 1,
            state: ThreadState::Dormant,
            note: "Waiting".into(),
        },
    )?;
    let ReaderPage::Scene { choices, .. } = reader.page(route.current()) else {
        unreachable!()
    };
    let mut later = route.clone();
    later.follow(&choices[0]);
    let next_board = reader.story_threads_with_decisions(root, &later)?;
    reader.save_thread(
        root,
        &later,
        &next_board,
        ThreadAction::Beat {
            id: 1,
            state: ThreadState::Resolved,
            note: "Later resolution".into(),
        },
    )?;
    let board = reader.story_threads_with_decisions(root, &route)?;
    let unapproved = approved.decide(root, &book, 1, Status::Pending)?;
    let renewed = unapproved.decide(root, &book, 1, Status::Approved)?;
    let changed = reader.story_threads_with_decisions(root, &route)?;
    let new = changed.decisions[0].0.clone();
    let relink = |decision| ThreadAction::Relink { id: 1, decision };
    let path = root.join(".qt/novelist/story-threads.json");
    let before = fs::read(&path)?;
    assert!(
        reader
            .save_thread(root, &route, &board, relink(new.clone()))
            .is_err()
    );
    assert!(
        reader
            .save_thread(root, &route, &changed, relink(original.clone()))
            .is_err()
    );
    let restricted = reader.story_threads(root, &route)?;
    assert!(
        reader
            .save_thread(root, &route, &restricted, relink(new.clone()))
            .is_err()
    );
    let away = reader.story_threads_with_decisions(root, &later)?;
    assert!(
        reader
            .save_thread(root, &later, &away, relink(new.clone()))
            .is_err()
    );
    assert_eq!(before, fs::read(&path)?);
    let fixed = reader.save_thread(root, &route, &changed, relink(new.clone()))?;
    assert!(fixed.threads[0].stale && !fixed.threads[0].invalid_decision);
    let fixed = reader.save_thread(root, &route, &fixed, ThreadAction::Confirm { id: 1 })?;
    assert!(!fixed.threads[0].stale);
    assert_eq!(
        fixed.threads[0].prior_decisions.as_slice(),
        std::slice::from_ref(&original)
    );
    assert_eq!(fixed.threads[0].state, ThreadState::Dormant);
    assert_eq!(fixed.threads[0].latest_note.as_deref(), Some("Waiting"));
    let downstream = reader.story_threads_with_decisions(root, &later)?;
    assert_eq!(downstream.threads[0].stale_since, Some(2));
    assert!(downstream.threads[0].stale);
    let reviewed =
        reader.save_thread(root, &later, &downstream, ThreadAction::Confirm { id: 1 })?;
    assert!(!reviewed.threads[0].stale);
    assert_eq!(reviewed.threads[0].state, ThreadState::Resolved);
    let fixed = reader.story_threads_with_decisions(root, &route)?;
    let saved = fs::read(&path)?;
    assert!(
        reader
            .save_thread(root, &route, &changed, relink(new.clone()))
            .is_err()
    );
    assert!(
        reader
            .save_thread(root, &route, &fixed, relink(new.clone()))
            .is_err()
    );
    assert_eq!(saved, fs::read(&path)?);
    assert!(
        renewed
            .compare_in_scope(root, &book, 0, 4, true)?
            .1
            .threads
            .unwrap()
            .is_empty()
    );
    let old: serde_json::Value = serde_json::from_slice(&before)?;
    let updated: serde_json::Value = serde_json::from_slice(&saved)?;
    for key in ["at", "plan", "beats"] {
        assert_eq!(old["records"][0][key], updated["records"][0][key]);
    }
    // Both the setup and the newly linked evidence drift. Replace with a
    // separately reviewed decision. Editing the anchor requires its own review.
    let text = "🌊 Evidence 0. Changed.";
    fs::write(root.join(book.scenes[0].path()), text)?;
    let mut replacement = proposal(&book, 0, Audience::Reader, "Kit");
    replacement.revision = digest(text);
    let current = ledger::open(root, &book)?
        .stage(root, &book, replacement, "Evidence")?
        .decide(root, &book, 5, Status::Approved)?;
    let reader = Reader::load(root)?;
    let route = reader.route().unwrap();
    let board = reader.story_threads_with_decisions(root, &route)?;
    assert!(board.threads[0].invalid_decision);
    let next = board.decisions[0].0.clone();
    assert_eq!(next.id, 5);
    let revised = reader.save_thread(root, &route, &board, relink(next.clone()))?;
    assert!(!revised.threads[0].invalid_decision);
    assert!(revised.threads[0].stale);
    assert_eq!(revised.threads[0].stale_since, Some(1));
    let confirmed = reader.save_thread(root, &route, &revised, ThreadAction::Confirm { id: 1 })?;
    assert!(!confirmed.threads[0].stale);
    assert_eq!(confirmed.threads[0].prior_decisions, [original, new]);
    assert_eq!(confirmed.threads[0].plan.decision.as_ref(), Some(&next));
    let undo = current.decide(root, &book, 5, Status::Pending)?;
    let affected = undo
        .compare_in_scope(root, &book, 0, 7, true)?
        .1
        .threads
        .unwrap();
    assert_eq!(affected[0].decision, 5);
    Ok(())
}

#[test]
fn possible_conflicts_are_scoped_adjacent_and_author_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let mut review = ledger::open(root, &book)?;
    for value in ["One", "Two", "Two", "Three"] {
        review = review.stage(
            root,
            &book,
            proposal(&book, 0, Audience::Reader, value),
            "Evidence",
        )?;
        review = review.decide(root, &book, review.revision(), Status::Approved)?;
    }
    for mut change in [
        proposal(&book, 0, Audience::Character("Ada".into()), "Private"),
        proposal(&book, 1, Audience::Reader, "Other scene"),
        {
            let mut c = proposal(&book, 0, Audience::Reader, "Later reveal");
            c.reveal = book.scenes[1].id.clone();
            c
        },
        {
            let mut c = proposal(&book, 0, Audience::Reader, "Other day");
            c.day += 1;
            c
        },
    ] {
        change.property = "Key holder".into();
        review = review.stage(root, &book, change, "Evidence")?;
        review = review.decide(root, &book, review.revision(), Status::Approved)?;
    }
    review = review.stage(
        root,
        &book,
        proposal(&book, 0, Audience::Reader, "Dismissed"),
        "Evidence",
    )?;
    review = review.decide(root, &book, review.revision(), Status::Dismissed)?;
    review = review.stage(
        root,
        &book,
        proposal(&book, 0, Audience::Reader, "Pending"),
        "Evidence",
    )?;
    let conflicts = review.possible_conflicts();
    assert_eq!(conflicts.len(), 2);
    assert_eq!(
        (
            conflicts[0].0.proposal.change.value.as_str(),
            conflicts[0].1.proposal.change.value.as_str()
        ),
        ("One", "Two")
    );
    assert_eq!(
        (
            conflicts[1].0.proposal.change.value.as_str(),
            conflicts[1].1.proposal.change.value.as_str()
        ),
        ("Two", "Three")
    );
    assert!(
        conflicts
            .iter()
            .all(|(a, b)| a.proposal.change.span == [2, 10] && b.proposal.change.span == [2, 10])
    );
    fs::write(root.join(book.scenes[0].path()), "Changed source")?;
    assert!(ledger::open(root, &book)?.possible_conflicts().is_empty());
    Ok(())
}

#[test]
fn world_plan_expands_only_the_exact_approved_ledger_span() -> Result<()> {
    use qt_novel::story_context::Task;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let book = setup(root)?;
    let path = root.join(book.scenes[0].path());
    let excerpt = "🌊 Café tide ".repeat(45);
    let source = format!(
        "BEFORE-PRIVATE-SOURCE\n{excerpt}\nAFTER-PRIVATE-SOURCE\n{}",
        "界".repeat(710)
    );
    fs::write(&path, &source)?;
    let start = source[..source.find(&excerpt).unwrap()].chars().count();
    let end = start + excerpt.chars().count();
    assert!((1..=700).contains(&(end - start)));

    let mut review = ledger::open(root, &book)?;
    for (audience, property) in [
        (Audience::World, "World law"),
        (Audience::Author, "Author plan"),
        (Audience::Character("Ada".into()), "Character belief"),
        (Audience::Narrator("Kit".into()), "Narrator knowledge"),
        (Audience::Reader, "Reader fact"),
    ] {
        let mut change = proposal(&book, 0, audience, "Approved value");
        change.property = property.into();
        change.revision = digest(&source);
        change.span = [start, end];
        review = review.stage(root, &book, change, &excerpt)?;
        let id = review.revision();
        review = review.decide(root, &book, id, Status::Approved)?;
    }
    let mut oversized = proposal(&book, 0, Audience::World, "Oversized value");
    oversized.property = "Long rule".into();
    oversized.revision = digest(&source);
    let tail = source.chars().count();
    oversized.span = [tail - 701, tail];
    review = review.stage(
        root,
        &book,
        oversized,
        &source.chars().skip(tail - 701).collect::<String>(),
    )?;
    let id = review.revision();
    review = review.decide(root, &book, id, Status::Approved)?;

    let req = Request {
        options: Options {
            audience: Audience::World,
            task: Task::Plan,
            facts: true,
            ..Default::default()
        },
        path: book.scenes[1].path(),
        prose: book.scenes[1].read(root)?,
        span: None,
        context_window: 16000,
        output_reserve: 900,
    };
    let shown = req.preview(root)?;
    let index = shown
        .sections
        .iter()
        .position(|s| s.text.contains("World law"))
        .unwrap();
    let long = shown
        .sections
        .iter()
        .position(|s| s.text.contains("Long rule"))
        .unwrap();
    let link = shown.expansion(index, 0).expect("approved world citation");
    assert!(shown.expansion(long, 0).is_none());
    assert!(!shown.prompt.contains(&excerpt));
    let expanded = req.expand(root, &shown, &link)?;
    assert_eq!(expanded.sections.last().unwrap().text, excerpt);
    assert!(!expanded.prompt.contains("BEFORE-PRIVATE-SOURCE"));
    assert!(!expanded.prompt.contains("AFTER-PRIVATE-SOURCE"));
    req.verify(root, &expanded)?;
    req.save_preview(root, &expanded, "local", "fixture")?;
    let reopened = req.reopen_preview(root, "local", "fixture")?;
    assert_eq!(reopened, expanded);
    assert!(
        req.reopen_preview(root, "local", "different-model")
            .is_err()
    );
    let removed = req.remove_planning_source(root, &reopened, reopened.sections.len() - 1)?;
    assert_eq!(removed.sections, shown.sections);
    assert_eq!(removed.prompt, shown.prompt);
    req.verify(root, &removed)?;

    // A caller cannot manufacture a wider or shifted citation by changing
    // the public preview fields before asking for an expansion.
    let mut forged = shown.clone();
    forged.sections[index].sources[0].span = Some([start - 1, end]);
    if let Some(fake) = forged.expansion(index, 0) {
        assert!(req.expand(root, &forged, &fake).is_err());
    } else {
        assert!(req.verify(root, &forged).is_err());
    }
    let mut changed_budget = req.clone();
    changed_budget.output_reserve += 1;
    assert!(changed_budget.expand(root, &shown, &link).is_err());
    let mut changed_task = req.clone();
    changed_task.options.task = Task::Continue;
    assert!(changed_task.expand(root, &shown, &link).is_err());

    for (audience, task, property, allowed) in [
        (Audience::Author, Task::Plan, "Author plan", false),
        (
            Audience::Character("Ada".into()),
            Task::Continue,
            "Character belief",
            false,
        ),
        (
            Audience::Narrator("Kit".into()),
            Task::Continue,
            "Narrator knowledge",
            false,
        ),
        (Audience::Reader, Task::Continue, "Reader fact", true),
    ] {
        let mut other = req.clone();
        other.options.audience = audience;
        other.options.task = task;
        let preview = other.preview(root)?;
        let i = preview
            .sections
            .iter()
            .position(|s| s.text.contains(property))
            .unwrap();
        assert_eq!(preview.expansion(i, 0).is_some(), allowed);
        assert!(other.expand(root, &preview, &link).is_err());
    }

    fs::write(&path, source.replace("Café", "Cafe"))?;
    assert!(req.expand(root, &shown, &link).is_err());
    assert!(req.verify(root, &expanded).is_err());
    fs::write(&path, &source)?;
    let mut change = proposal(&book, 0, Audience::World, "New value");
    change.property = "Another law".into();
    change.revision = digest(&source);
    change.span = [start, end];
    review = review.stage(root, &book, change, &excerpt)?;
    let id = review.revision();
    review.decide(root, &book, id, Status::Approved)?;
    assert!(req.expand(root, &shown, &link).is_err());
    assert!(req.verify(root, &expanded).is_err());
    assert!(req.reopen_preview(root, "local", "fixture").is_err());
    Ok(())
}
