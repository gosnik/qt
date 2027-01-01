use anyhow::Result;
use chrono::NaiveDate;
use qt_novel::{Book, Progress};
use std::fs;

fn book(root: &std::path::Path) -> Result<Book> {
    let mut book = Book::create(root, "Progress")?;
    book.add_scene(root, "Second")?;
    fs::write(
        root.join("manuscript/scene-001.md"),
        "Café [sea](harbor.md)\r\ntoday",
    )?;
    fs::write(
        root.join("manuscript/scene-002.md"),
        "A title\r\n\r\nblue sea",
    )?;
    Ok(book)
}

#[test]
fn projected_counts_ignore_markdown_title_metadata_and_track_visible_edits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let book = book(root.path())?;
    let day = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
    let first = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(first.counts.values().sum::<usize>(), 7);
    let baseline = first.baseline.unwrap();
    assert_eq!(baseline, 7);

    // Changing only the hidden link destination/title does not alter projected prose.
    fs::write(
        root.path().join("manuscript/scene-001.md"),
        "Café [sea](different.md \"a hidden title\")\r\ntoday",
    )?;
    let unchanged = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(unchanged.counts.values().sum::<usize>(), 7);
    assert_eq!(unchanged.baseline, Some(7));

    fs::write(
        root.path().join("manuscript/scene-001.md"),
        "Café [sea](different.md \"a hidden title\")\r\ntoday visible",
    )?;
    let edited = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(edited.counts.values().sum::<usize>(), 8);
    assert_eq!(
        edited.counts.values().sum::<usize>() as i64 - edited.baseline.unwrap(),
        1
    );
    let reloaded = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(reloaded.baseline, Some(7));
    assert_eq!(reloaded.counts, edited.counts);
    Ok(())
}

#[test]
fn effective_baseline_migrates_once_and_preserves_old_earned_delta() -> Result<()> {
    let root = tempfile::tempdir()?;
    let book = book(root.path())?;
    let day = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
    fs::create_dir_all(root.path().join(".qt"))?;
    fs::write(root.path().join(".qt/words-2026-12-30.txt"), "5")?;
    // The source has 13 words, including six hidden title words.
    let scene = root.path().join("manuscript/scene-001.md");
    fs::write(
        &scene,
        "Café [sea](harbor.md \"one two three four five six\")\r\ntoday",
    )?;
    let progress = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(progress.baseline, Some(-1));
    assert_eq!(
        fs::read_to_string(root.path().join(".qt/words-2026-12-30.txt"))?,
        "5"
    );
    assert!(root.path().join(".qt/prose-words-2026-12-30.txt").is_file());
    fs::write(&scene, "Café [sea](harbor.md)\r\ntoday")?;
    let again = Progress::load_for_day(root.path(), &book, day)?;
    assert_eq!(again.baseline, progress.baseline);

    fs::write(root.path().join(".qt/words-2026-12-31.txt"), "not-a-number")?;
    let malformed = Progress::load_for_day(
        root.path(),
        &book,
        NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
    )?;
    assert_eq!(malformed.baseline, None);
    assert!(!root.path().join(".qt/prose-words-2026-12-31.txt").exists());
    fs::write(root.path().join(".qt/prose-words-2027-01-01.txt"), "bad")?;
    let malformed_new = Progress::load_for_day(
        root.path(),
        &book,
        NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
    )?;
    assert_eq!(malformed_new.baseline, None);
    assert_eq!(
        fs::read_to_string(root.path().join(".qt/prose-words-2027-01-01.txt"))?,
        "bad"
    );
    Ok(())
}
