use anyhow::Result;
use qt_novel::{Book, PassageContract, Reader, ReviewMode, StoryStructure, Viewpoint};
use std::fs;

const FILE: &str = ".qt/novelist/passage-contracts.json";
const PRIVATE: &str = "Author-only: the torch is a decoy";

fn rules() -> PassageContract {
    PassageContract {
        pov: "Ada".into(),
        tone: "Uncertain".into(),
        objective: PRIVATE.into(),
        requires: ["map".into()].into(),
        forbids: ["alarm".into()].into(),
        outcomes: ["map".into()].into(),
        choices: ["Leave".into()].into(),
        emotions: Vec::new(),
    }
}

#[test]
fn contract_distinguishes_entry_and_exit_and_checks_each_arrival_privately() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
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
    graph
        .discoveries
        .insert(bridge.clone(), ["map".into()].into());
    let first = graph.choices.get_mut(&start).unwrap();
    first[0].rules.grant.insert("alarm".into());
    first[1].rules.remove.insert("alarm".into());
    first[1].rules.grant.insert("map".into());
    graph.choices.get_mut(&bridge).unwrap()[1]
        .rules
        .forbids
        .insert("alarm".into());
    graph.save(root)?;
    let reader = Reader::load(root)?;
    let mut hurry = reader.route().unwrap();
    hurry.follow(&graph.choices[&start][0]);
    hurry.save(root, "hurry")?;
    let before = reader.prepare_review(root, &hurry, ReviewMode::Branch)?;
    let empty = reader.passage_contract(root, &hurry)?;
    assert!(empty.contract.is_none() && !root.join(FILE).exists());
    let mut invalid = rules();
    invalid.forbids.insert("map".into());
    assert!(
        reader
            .save_passage_contract(root, &hurry, &empty.pin(), Some(invalid))
            .is_err()
    );
    assert!(!root.join(FILE).exists());
    let saved = reader.save_passage_contract(root, &hurry, &empty.pin(), Some(rules()))?;
    let check = &saved.checks[0];
    assert_eq!(check.visit, 2);
    assert_eq!(check.missing, ["map"]);
    assert!(check.unmet.is_empty());
    assert_eq!(check.forbidden, ["alarm"]);
    assert_eq!(check.unavailable, ["Leave"]);
    assert!(
        reader
            .save_passage_contract(root, &hurry, &empty.pin(), None)
            .is_err()
    );
    let mut path = hurry.clone();
    path.follow(&graph.choices[&bridge][0]);
    path.follow(&graph.choices[&start][1]);
    let report = reader.convergence(root, &path, "hurry", &Viewpoint::Reader)?;
    let [a, b] = report.contract.unwrap();
    assert_eq!((a.len(), b.len()), (2, 1));
    assert!(!a[0].satisfied() && !b[0].satisfied());
    assert!(a[1].satisfied() && a[1].visit == 4);
    path.back();
    assert!(reader.passage_contract(root, &path)?.contract.is_none());
    assert_eq!(
        before.prompt(),
        reader
            .prepare_review(root, &hurry, ReviewMode::Branch)?
            .prompt()
    );
    let output = tempfile::tempdir()?;
    let out = output.path();
    qt_novel::export_route_markdown(root, &hurry, &out.join("route.md"))?;
    qt_novel::export_interactive_html(root, "bridge", &out.join("bridge.html"))?;
    qt_novel::export_reader_package(root, "bridge", &out.join("reader"))?;
    qt_novel::export_author_bible(root, "bridge", &out.join("bible"))?;
    for path in [
        "bridge.html",
        "route.md",
        "reader/reader-package.json",
        "bible/author-bible.json",
    ] {
        assert!(!fs::read_to_string(out.join(path))?.contains(PRIVATE));
    }
    assert!(!out.join("reader").join(FILE).exists());
    let original = fs::read(root.join(FILE))?;
    fs::write(root.join(book.scenes[1].path()), "changed")?;
    assert!(
        reader
            .save_passage_contract(root, &hurry, &saved.pin(), None)
            .is_err()
    );
    assert_eq!(original, fs::read(root.join(FILE))?);
    Ok(())
}

#[test]
fn contracts_restore_with_managed_and_linked_prose_and_fork_independently() -> Result<()> {
    for project in [true, false] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::write(root.join("draft.md"), "A plain draft.")?;
        assert!(Reader::load(root).is_err());
        assert!(!root.join("novel.json").exists() && !root.join(FILE).exists());
        let book = if project {
            Book::start_project(
                root,
                Some(("draft.md".into(), "Start".into(), "One".into())),
            )?
        } else {
            Book::create(root, "Start")?
        };
        let reader = Reader::load(root)?;
        let route = reader.route().unwrap();
        let empty = reader.passage_contract(root, &route)?;
        let prior = book.create_snapshot(root, "legacy")?;
        let saved = reader.save_passage_contract(root, &route, &empty.pin(), Some(rules()))?;
        let snapshot = book.create_snapshot(root, "saved")?;
        let alt = book.create_alternate(root, "alternative")?;
        let other = root.join(".qt/alternates").join(alt.id);
        let fork = Reader::load(&other)?;
        let fork_route = fork.route().unwrap();
        assert!(
            fork.save_passage_contract(&other, &fork_route, &saved.pin(), None)
                .is_err()
        );
        let review = fork.passage_contract(&other, &fork_route)?;
        assert_eq!(review.contract, Some(rules()));
        fork.save_passage_contract(&other, &fork_route, &review.pin(), None)?;
        assert_eq!(
            reader.passage_contract(root, &route)?.contract,
            Some(rules())
        );
        reader.save_passage_contract(root, &route, &saved.pin(), None)?;
        Book::restore_snapshot(root, &snapshot.id)?;
        assert_eq!(
            reader.passage_contract(root, &route)?.contract,
            Some(rules())
        );
        let file = root.join(".qt/snapshots").join(&snapshot.id).join(FILE);
        fs::write(file, b"{}")?;
        assert!(Book::restore_snapshot(root, &snapshot.id).is_err());
        assert_eq!(
            reader.passage_contract(root, &route)?.contract,
            Some(rules())
        );
        Book::restore_snapshot(root, &prior.id)?;
        assert!(!root.join(FILE).exists());
        assert_eq!(fs::read_to_string(root.join("draft.md"))?, "A plain draft.");
    }
    Ok(())
}

#[test]
fn invalid_private_store_cannot_be_overwritten_by_an_open_editor() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    Book::create(root, "Start")?;
    let reader = Reader::load(root)?;
    let route = reader.route().unwrap();
    let empty = reader.passage_contract(root, &route)?;
    let path = root.join(FILE);
    fs::create_dir_all(path.parent().unwrap())?;
    for bytes in [b"{}".to_vec(), vec![b' '; 2 * 1024 * 1024 + 1]] {
        fs::write(&path, &bytes)?;
        assert!(reader.passage_contract(root, &route).is_err());
        assert!(
            reader
                .save_passage_contract(root, &route, &empty.pin(), Some(rules()))
                .is_err()
        );
        assert_eq!(fs::read(&path)?, bytes);
    }
    #[cfg(unix)]
    {
        fs::remove_file(&path)?;
        let external = tempfile::NamedTempFile::new()?;
        fs::write(external.path(), br#"{"schema":1,"revision":1,"scenes":{}}"#)?;
        std::os::unix::fs::symlink(external.path(), &path)?;
        assert!(reader.passage_contract(root, &route).is_err());
        assert!(
            reader
                .save_passage_contract(root, &route, &empty.pin(), Some(rules()))
                .is_err()
        );
        assert!(path.is_symlink());
    }
    Ok(())
}
