use anyhow::Result;
use qt_novel::{
    Book, Choice, Reader, ReaderPage, ReadingRoute, StoryStructure,
    story_ledger::{ArrivalReview, Status},
};
use std::{fs, path::Path};

fn fixture(root: &Path) -> Result<(Book, StoryStructure)> {
    let mut book = Book::create(root, "Arrival memory")?;
    for title in ["Left", "Right", "Merge", "End"] {
        book.add_scene(root, title)?;
    }
    for (i, scene) in book.scenes.iter_mut().enumerate() {
        scene.day = [1, 2, 2, 3, 4][i];
        fs::write(
            root.join(scene.path()),
            format!("Scene {i}: the lantern glows.\n"),
        )?;
    }
    book.save(root)?;
    let ids: Vec<_> = book.scenes.iter().map(|s| s.id.clone()).collect();
    let mut graph = StoryStructure::default();
    graph.set_entry(&ids[0]);
    for (source, label, target) in [
        (0, "Left", 1),
        (0, "Right", 2),
        (1, "Merge", 3),
        (2, "Merge", 3),
        (3, "Loop", 1),
        (3, "Finish", 4),
    ] {
        graph.add_choice(&ids[source], label, &ids[target])?;
    }
    graph.toggle_ending(&ids[4])?;
    graph.save(root)?;
    Ok((book, graph))
}
fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("missing scene")
    };
    let choice: Choice = choices
        .into_iter()
        .find(|choice| choice.label == label)
        .expect("missing choice");
    route.follow(&choice);
}
fn path(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        take(reader, &mut route, label);
    }
    route
}

#[test]
fn reviewed_arrival_is_prefix_scoped_across_equal_state_merge_back_resume_and_loop() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, _) = fixture(root)?;
    let reader = Reader::load(root)?;
    let mut left = path(&reader, &["Left", "Merge"]);
    let right = path(&reader, &["Right", "Merge"]);
    let review = ArrivalReview::load(root, &reader, &left)?;
    assert!(review.prose().contains("the lantern glows"));
    assert!(review.stage(root, "Lantern", "Lit", "not present").is_err());
    let review = review.stage(root, "Lantern", "Lit", "lantern glows")?;
    let id = review.items().last().unwrap().id;
    let pending = review.items().last().unwrap();
    assert_eq!(pending.status, Status::Pending);
    assert_eq!(pending.visit, 3);
    assert_eq!(pending.day, 3);
    assert_eq!(pending.quote, "lantern glows");
    assert_eq!(pending.previous, None);
    let approved = review.decide(root, id, Status::Approved)?;
    assert!(
        approved
            .items()
            .iter()
            .any(|item| item.id == id && item.current && !item.stale)
    );
    let other = ArrivalReview::load(root, &reader, &right)?;
    assert!(
        !other
            .items()
            .iter()
            .any(|item| item.id == id && item.current)
    );
    left.save(root, "left")?;
    let (resumed_reader, resumed) = Reader::resume(root, "left")?;
    assert!(
        ArrivalReview::load(root, &resumed_reader, &resumed)?
            .items()
            .iter()
            .any(|item| item.id == id && item.current)
    );
    left.back();
    assert!(
        !ArrivalReview::load(root, &reader, &left)?
            .items()
            .iter()
            .any(|item| item.id == id && item.current)
    );
    take(&reader, &mut left, "Merge");
    take(&reader, &mut left, "Loop");
    // The reader remembers visiting day three, but the current scene is day two.
    let flashback = ArrivalReview::load(root, &reader, &left)?;
    assert!(
        flashback
            .items()
            .iter()
            .any(|item| item.id == id && !item.current && !item.stale)
    );
    take(&reader, &mut left, "Merge");
    let later = ArrivalReview::load(root, &reader, &left)?;
    assert!(
        later
            .items()
            .iter()
            .any(|item| item.id == id && item.current)
    );
    let newer = later.stage(root, "Lantern", "Dim", "lantern glows")?;
    let item = newer.items().last().unwrap();
    assert_eq!(item.previous, Some(id));
    assert_eq!(item.visit, 5);
    assert_eq!(item.day, 3);
    assert_eq!(book.scenes.len(), 5);
    Ok(())
}

#[test]
fn arrival_review_rejects_ambiguous_stale_and_withdrawn_predecessors() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, _) = fixture(root)?;
    let reader = Reader::load(root)?;
    let route = path(&reader, &["Left", "Merge"]);
    let file = root.join(book.scenes[3].path());
    let original = fs::read_to_string(&file)?;
    let review = ArrivalReview::load(root, &reader, &route)?;
    assert!(review.stage(root, "Lantern", "Lit", "e").is_err());
    let staged = review.stage(root, "Lantern", "Lit", "lantern glows")?;
    let id = staged.items().last().unwrap().id;
    fs::write(&file, "Changed passage")?;
    assert!(staged.decide(root, id, Status::Approved).is_err());
    fs::write(&file, &original)?;
    let approved = staged.decide(root, id, Status::Approved)?;
    let next = approved.stage(root, "Lantern", "Dim", "lantern glows")?;
    let successor = next.items().last().unwrap().id;
    assert_eq!(next.items().last().unwrap().previous, Some(id));
    let withdrawn = next.decide(root, id, Status::Dismissed)?;
    assert!(withdrawn.decide(root, successor, Status::Approved).is_err());
    let refreshed = ArrivalReview::load(root, &reader, &route)?;
    assert!(
        !refreshed
            .items()
            .iter()
            .any(|item| item.id == successor && item.current)
    );
    Ok(())
}

#[test]
fn arrival_memory_stays_private_and_restores_with_book_checkpoints_and_alternates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (book, _) = fixture(root)?;
    let reader = Reader::load(root)?;
    let route = path(&reader, &["Left", "Merge"]);
    let review = ArrivalReview::load(root, &reader, &route)?.stage(
        root,
        "Hidden",
        "PRIVATE_ARRIVAL_CANARY",
        "lantern glows",
    )?;
    let id = review.items().last().unwrap().id;
    review.decide(root, id, Status::Approved)?;
    let snapshot = book.create_snapshot(root, "arrival")?;
    let fork = book.create_alternate(root, "fork")?;
    let fork_root = root.join(".qt/alternates").join(&fork.id);
    let fork_reader = Reader::load(&fork_root)?;
    let fork_route = path(&fork_reader, &["Left", "Merge"]);
    let fork_review = ArrivalReview::load(&fork_root, &fork_reader, &fork_route)?;
    assert!(
        fork_review
            .items()
            .iter()
            .any(|item| item.value == "PRIVATE_ARRIVAL_CANARY" && item.current)
    );
    let edited = fork_review.stage(&fork_root, "Hidden", "FORK_ONLY", "lantern glows")?;
    let fork_id = edited.items().last().unwrap().id;
    edited.decide(&fork_root, fork_id, Status::Approved)?;
    assert!(
        !ArrivalReview::load(root, &reader, &route)?
            .items()
            .iter()
            .any(|item| item.value == "FORK_ONLY")
    );
    let output = tempfile::tempdir()?;
    qt_novel::export_interactive_html(root, "arrival", &output.path().join("story.html"))?;
    assert!(
        !fs::read_to_string(output.path().join("story.html"))?.contains("PRIVATE_ARRIVAL_CANARY")
    );
    let before = reader.prepare_review(root, &route, qt_novel::ReviewMode::Branch)?;
    assert!(!before.prompt().contains("PRIVATE_ARRIVAL_CANARY"));
    let current = ArrivalReview::load(root, &reader, &route)?;
    current.decide(root, id, Status::Dismissed)?;
    Book::restore_snapshot(root, &snapshot.id)?;
    let fresh = Reader::load(root)?;
    let restored = path(&fresh, &["Left", "Merge"]);
    assert!(
        ArrivalReview::load(root, &fresh, &restored)?
            .items()
            .iter()
            .any(|item| item.id == id && item.current)
    );
    Ok(())
}
