use anyhow::Result;
use qt_novel::{
    Book, EditorialComment, FeedbackStatus, decide_feedback, export_feedback,
    export_reader_package, import_feedback, review_feedback,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const STORY_ID: &str = "feedback-story";
const SCENE_ID: &str = "scene-001";
const PROSE: &str = "Before.\nExact passage.\nAfter.\n";

fn comment(id: &str) -> EditorialComment {
    EditorialComment {
        id: id.into(),
        scene: SCENE_ID.into(),
        quote: "Exact passage.".into(),
        comment: "Clarify the image.".into(),
    }
}

fn setup() -> Result<(TempDir, PathBuf, PathBuf)> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("book");
    Book::create(&root, "Feedback story")?;
    fs::write(root.join(format!("manuscript/{SCENE_ID}.md")), PROSE)?;

    let edition = temp.path().join("edition");
    export_reader_package(&root, STORY_ID, &edition)?;
    let feedback = temp.path().join("feedback.json");
    export_feedback(&edition, vec![comment("note-1")], &feedback)?;
    Ok((temp, root, feedback))
}

fn edited_feedback(source: &Path, destination: &Path, edit: impl FnOnce(&mut Value)) -> Result<()> {
    let mut value: Value = serde_json::from_slice(&fs::read(source)?)?;
    edit(&mut value);
    fs::write(destination, serde_json::to_vec_pretty(&value)?)?;
    Ok(())
}

#[test]
fn import_is_idempotent_and_preserves_an_existing_review() -> Result<()> {
    let (_temp, root, feedback) = setup()?;
    let edition = root.parent().unwrap().join("edition");

    assert_eq!(import_feedback(&root, STORY_ID, &edition, &feedback)?, 1);
    let review = review_feedback(&root)?.pop().unwrap();
    decide_feedback(&root, &review, FeedbackStatus::Addressed)?;

    assert_eq!(import_feedback(&root, STORY_ID, &edition, &feedback)?, 0);
    let reviews = review_feedback(&root)?;
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].status(), FeedbackStatus::Addressed);
    Ok(())
}

#[test]
fn rejected_feedback_is_atomic_for_tampering_and_id_conflicts() -> Result<()> {
    let (temp, root, feedback) = setup()?;
    let edition = temp.path().join("edition");

    for (name, edit) in [
        (
            "revision",
            Box::new(|value: &mut Value| value["revision_id"] = json!("other"))
                as Box<dyn Fn(&mut Value)>,
        ),
        (
            "story",
            Box::new(|value: &mut Value| value["story_id"] = json!("other-story")),
        ),
        (
            "quote",
            Box::new(|value: &mut Value| value["comments"][0]["quote"] = json!("invented passage")),
        ),
    ] {
        let altered = temp.path().join(format!("{name}.json"));
        edited_feedback(&feedback, &altered, edit)?;
        assert!(import_feedback(&root, STORY_ID, &edition, &altered).is_err());
        assert!(
            review_feedback(&root)?.is_empty(),
            "{name} feedback was imported"
        );
        assert!(!root.join(".qt/editorial-feedback.json").exists());
    }

    assert_eq!(import_feedback(&root, STORY_ID, &edition, &feedback)?, 1);
    let review = review_feedback(&root)?.pop().unwrap();
    decide_feedback(&root, &review, FeedbackStatus::Addressed)?;

    let conflict = temp.path().join("conflict.json");
    edited_feedback(&feedback, &conflict, |value| {
        let mut new = value["comments"][0].clone();
        new["id"] = json!("note-2");
        let mut conflicting = value["comments"][0].clone();
        conflicting["comment"] = json!("Different advice.");
        value["comments"] = json!([new, conflicting]);
    })?;
    assert!(import_feedback(&root, STORY_ID, &edition, &conflict).is_err());
    let reviews = review_feedback(&root)?;
    assert_eq!(reviews.len(), 1, "partial conflict batch was persisted");
    assert_eq!(reviews[0].id(), "note-1");
    assert_eq!(reviews[0].status(), FeedbackStatus::Addressed);
    Ok(())
}

#[test]
fn reviews_detect_stale_decisions_and_scene_conflicts() -> Result<()> {
    let (temp, root, feedback) = setup()?;
    let edition = temp.path().join("edition");
    import_feedback(&root, STORY_ID, &edition, &feedback)?;

    let shown = review_feedback(&root)?.pop().unwrap();
    let manuscript = root.join(format!("manuscript/{SCENE_ID}.md"));
    fs::write(&manuscript, "Before.\nExact passage. Revised.\nAfter.\n")?;
    assert!(decide_feedback(&root, &shown, FeedbackStatus::Dismissed).is_err());
    assert!(review_feedback(&root)?[0].target.contains("unique match"));

    fs::write(&manuscript, "Exact passage.\nExact passage.\n")?;
    assert!(
        review_feedback(&root)?[0]
            .target
            .contains("Ambiguous passage")
    );

    fs::write(&manuscript, "A replacement passage.")?;
    assert!(
        review_feedback(&root)?[0]
            .target
            .contains("Passage not found")
    );
    fs::remove_file(&manuscript)?;
    assert_eq!(
        review_feedback(&root)?[0].target,
        "Missing scene or manuscript file"
    );
    Ok(())
}

#[test]
fn editorial_feedback_never_overwrites_prose_or_enters_reader_exports() -> Result<()> {
    let (temp, root, feedback) = setup()?;
    let edition = temp.path().join("edition");
    import_feedback(&root, STORY_ID, &edition, &feedback)?;
    let review = review_feedback(&root)?.pop().unwrap();
    decide_feedback(&root, &review, FeedbackStatus::Dismissed)?;

    assert_eq!(
        fs::read_to_string(root.join(format!("manuscript/{SCENE_ID}.md")))?,
        PROSE
    );
    let republished = temp.path().join("republished");
    export_reader_package(&root, STORY_ID, &republished)?;
    assert_eq!(
        fs::read_to_string(republished.join(format!("manuscript/{SCENE_ID}.md")))?,
        PROSE
    );
    assert!(!republished.join(".qt").exists());
    let manifest = fs::read_to_string(republished.join("reader-package.json"))?;
    assert!(!manifest.contains("note-1"));
    assert!(!manifest.contains("Clarify the image."));
    Ok(())
}

#[test]
fn reviewed_export_rejects_edition_drift_even_when_quote_still_matches() -> Result<()> {
    let (temp, _, _) = setup()?;
    let edition = temp.path().join("edition");
    let revision = qt_novel::load_reader_package(&edition)?.revision_id();
    let destination = edition.join("reader-feedback.json");
    let scene = edition.join(format!("manuscript/{SCENE_ID}.md"));
    fs::write(&scene, format!("{PROSE}Extra paragraph.\n"))?;
    let write = || {
        qt_novel::export_reviewed_feedback(
            &edition,
            &revision,
            vec![comment("reader")],
            &destination,
        )
    };
    assert!(write().unwrap_err().to_string().contains("edition changed"));
    assert!(!destination.exists());
    fs::write(&scene, PROSE)?;
    write()?;
    let original = fs::read(&destination)?;
    assert!(write().is_err());
    assert_eq!(fs::read(&destination)?, original);
    Ok(())
}
