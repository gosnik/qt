use anyhow::Result;
use qt_novel::{
    Book, Choice, Reader, ReaderPage, ReadingRoute, StoryStructure, Viewpoint,
    story_ledger::{ArrivalItem, ArrivalReview, Status},
};
use std::{fs, path::Path};

fn fixture(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "Branch decisions")?;
    for title in ["Left", "Right", "Merge", "End"] {
        book.add_scene(root, title)?;
    }
    for (i, scene) in book.scenes.iter_mut().enumerate() {
        scene.day = [1, 2, 2, 3, 4][i];
        fs::write(
            root.join(scene.path()),
            format!("Scene {i}: lantern glows.\n"),
        )?;
    }
    book.save(root)?;
    let ids = book.scenes.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
    let mut graph = StoryStructure::default();
    graph.set_entry(&ids[0]);
    for (from, label, to) in [
        (0, "Left", 1),
        (0, "Right", 2),
        (1, "Merge", 3),
        (2, "Merge", 3),
        (3, "Finish", 4),
    ] {
        graph.add_choice(&ids[from], label, &ids[to])?;
    }
    graph.toggle_ending(&ids[4])?;
    graph.save(root)?;
    Ok(book)
}

fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("expected a scene");
    };
    let choice: Choice = choices.into_iter().find(|c| c.label == label).unwrap();
    route.follow(&choice);
}

fn path(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        take(reader, &mut route, label);
    }
    route
}

fn approve(
    root: &Path,
    reader: &Reader,
    route: &ReadingRoute,
    property: &str,
    value: &str,
) -> Result<usize> {
    let review = ArrivalReview::load(root, reader, route)?;
    let staged = review.stage(root, property, value, "lantern glows")?;
    let id = staged.items().last().unwrap().id;
    staged.decide(root, id, Status::Approved)?;
    Ok(id)
}

fn find<'a>(items: &'a [ArrivalItem], property: &str) -> Option<&'a ArrivalItem> {
    items.iter().find(|item| item.property == property)
}

#[test]
fn comparison_keeps_branch_approvals_private_and_distinguishes_values_and_identity() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = fixture(root)?;
    let reader = Reader::load(root)?;
    let start = path(&reader, &[]);
    let shared = approve(root, &reader, &start, "Weather", "Rain")?;
    let left_at = path(&reader, &["Left"]);
    let right_at = path(&reader, &["Right"]);
    let left_equal = approve(root, &reader, &left_at, "Signal", "Lit")?;
    let right_equal = approve(root, &reader, &right_at, "Signal", "Lit")?;
    approve(root, &reader, &left_at, "Holder", "Ada")?;
    approve(root, &reader, &right_at, "Holder", "Jo")?;
    let mut left = path(&reader, &["Left", "Merge"]);
    let right = path(&reader, &["Right", "Merge"]);
    right.save(root, "right")?;
    let ordinary = reader.convergence(root, &left, "right", &Viewpoint::Reader)?;
    assert!(ordinary.ledger.is_none() && ordinary.branch_decisions.is_none());
    let report = reader.convergence_with_ledger(root, &left, "right")?;
    let [a, b] = report.branch_decisions.as_ref().unwrap();
    assert_eq!(find(a, "Weather").unwrap().id, shared);
    assert_eq!(find(b, "Weather").unwrap().id, shared);
    assert_eq!(find(a, "Signal").unwrap().id, left_equal);
    assert_eq!(find(b, "Signal").unwrap().id, right_equal);
    assert_ne!(left_equal, right_equal);
    assert_eq!(
        find(a, "Signal").unwrap().value,
        find(b, "Signal").unwrap().value
    );
    assert_eq!(find(a, "Holder").unwrap().value, "Ada");
    assert_eq!(find(b, "Holder").unwrap().value, "Jo");

    left.back();
    assert!(
        reader
            .convergence_with_ledger(root, &left, "right")
            .is_err()
    );
    take(&reader, &mut left, "Merge");
    assert!(
        reader
            .convergence_with_ledger(root, &left, "right")?
            .branch_decisions
            .is_some()
    );

    // Changing the left source invalidates its approvals without affecting
    // the shared or right-side decisions. A stale reader must refuse first.
    fs::write(root.join(book.scenes[1].path()), "Changed source.\n")?;
    assert!(
        reader
            .convergence_with_ledger(root, &left, "right")
            .is_err()
    );
    let fresh = Reader::load(root)?;
    let report = fresh.convergence_with_ledger(root, &left, "right")?;
    let [a, b] = report.branch_decisions.as_ref().unwrap();
    assert_eq!(find(a, "Weather").unwrap().id, shared);
    assert!(find(a, "Signal").is_none() && find(a, "Holder").is_none());
    assert_eq!(find(b, "Signal").unwrap().id, right_equal);
    assert_eq!(find(b, "Holder").unwrap().value, "Jo");
    Ok(())
}
