use anyhow::Result;
use qt_novel::{
    Book,
    story_context::{Options, Request, Task},
    story_ledger::{self as ledger, Audience, Change, Status},
    writer_profile::{self, Evidence, Profile, digest},
};
use std::{fs, path::Path};

const READER: &str = "READER_DISCLOSURE_CANARY";
const ADA: &str = "ADA_DISCLOSURE_CANARY";
const JO: &str = "JO_DISCLOSURE_CANARY";
const NARRATOR: &str = "NARRATOR_DISCLOSURE_CANARY";
const AUTHOR: &str = "AUTHOR_PLAN_CANARY";
const WORLD: &str = "WORLD_STATE_CANARY";
const RULE: &str = "AUTHOR_RULE_CANARY";
const STYLE: &str = "APPROVED_STYLE_CANARY";

fn setup(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "Scoped roles")?;
    for title in [
        "Reader", "Ada", "Jo", "Narrator", "Author", "World", "Working",
    ] {
        book.add_scene(root, title)?;
    }
    for (i, scene) in book.scenes.iter().enumerate() {
        fs::write(root.join(scene.path()), format!("Source passage {i}."))?;
    }
    fs::write(root.join("style.md"), RULE)?;
    let mut review = ledger::open(root, &book)?;
    for (i, (audience, value)) in [
        (Audience::Reader, READER),
        (Audience::Character("Ada".into()), ADA),
        (Audience::Character("Jo".into()), JO),
        (Audience::Narrator("Voice".into()), NARRATOR),
        (Audience::Author, AUTHOR),
        (Audience::World, WORLD),
    ]
    .into_iter()
    .enumerate()
    {
        let scene = &book.scenes[i];
        let source = scene.read(root)?;
        review = review.stage(
            root,
            &book,
            Change {
                property: format!("Property {i}"),
                value: value.into(),
                day: scene.day,
                audience,
                scene: scene.id.clone(),
                span: [0, source.chars().count()],
                revision: digest(&source),
                reveal: scene.id.clone(),
            },
            &source,
        )?;
        review = review.decide(root, &book, review.revision(), Status::Approved)?;
    }
    let first = &book.scenes[0];
    let hash = digest(&first.read(root)?);
    writer_profile::save(
        root,
        None,
        Profile {
            preserve: STYLE.into(),
            sources: vec![Evidence {
                path: first.path(),
                digest: hash.clone(),
                document_digest: hash,
                ..Default::default()
            }],
            ..Default::default()
        },
    )?;
    Ok(book)
}

fn request(book: &Book, root: &Path, task: Task, audience: Audience) -> Result<Request> {
    let scene = book.scenes.last().unwrap();
    Ok(Request {
        options: Options {
            task,
            audience,
            facts: true,
            ..Default::default()
        },
        path: scene.path(),
        prose: scene.read(root)?,
        span: None,
        context_window: 32 * 1024,
        output_reserve: 1024,
    })
}

#[test]
fn role_audiences_and_source_authority_are_separate() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = setup(root)?;
    let scopes = [
        (Audience::Reader, READER),
        (Audience::Character("Ada".into()), ADA),
        (Audience::Character("Jo".into()), JO),
        (Audience::Narrator("Voice".into()), NARRATOR),
        (Audience::Author, AUTHOR),
        (Audience::World, WORLD),
    ];
    for task in [
        Task::Continue,
        Task::LineEdit,
        Task::Review,
        Task::Style,
        Task::Pacing,
        Task::Extract,
        Task::Plan,
    ] {
        for (audience, expected) in &scopes {
            let mut req = request(&book, root, task, audience.clone())?;
            // Editorial style and pacing never receive state. Extraction accepts
            // the working passage only.
            let allowed = match task {
                Task::Plan => matches!(audience, Audience::Author | Audience::World),
                Task::Continue | Task::LineEdit | Task::Review => {
                    matches!(
                        audience,
                        Audience::Reader | Audience::Character(_) | Audience::Narrator(_)
                    )
                }
                Task::Style | Task::Pacing | Task::Extract => false,
            };
            if matches!(audience, Audience::Character(_) | Audience::Narrator(_)) {
                // Request all general retrieval options. Named scopes must
                // still exclude reader passages and their source links.
                req.options.summaries = true;
                req.options.examples = true;
                req.options.query = "Source passage".into();
            }
            let result = req.preview(root);
            assert_eq!(result.is_ok(), allowed, "{task:?} / {audience:?}");
            if allowed {
                let preview = result?;
                for (_, marker) in &scopes {
                    assert_eq!(
                        preview.prompt.contains(marker),
                        marker == expected,
                        "{task:?} / {audience:?} / {marker}"
                    );
                }
                assert!(!preview.prompt.contains(STYLE));
                if task == Task::Plan {
                    let mut styled = req.clone();
                    styled.options.style = true;
                    assert!(styled.preview(root)?.prompt.contains(STYLE));
                }
                if matches!(audience, Audience::Character(_) | Audience::Narrator(_)) {
                    assert!(!preview.prompt.contains(RULE));
                    assert!(!preview.depends_on(Path::new("style.md")));
                    assert!((0..preview.sections.len()).all(|i| preview.expansion(i, 0).is_none()));
                    for section in &preview.sections {
                        for source in &section.sources {
                            assert!(!preview.depends_on(&book.scenes[0].path()), "{source:?}");
                        }
                    }
                }
            }
            if matches!(audience, Audience::Character(_) | Audience::Narrator(_)) {
                req.options.style = true;
                assert!(
                    req.preview(root).is_err(),
                    "Writer Style: {task:?} / {audience:?}"
                );
            }
        }
    }
    // Reader-only editorial tasks work when their state options are off.
    for task in [Task::Style, Task::Pacing, Task::Extract] {
        let mut req = request(&book, root, task, Audience::Reader)?;
        req.options.facts = false;
        assert!(req.preview(root).is_ok(), "{task:?}");
    }
    Ok(())
}

#[test]
fn review_requires_exact_scoped_citations_and_rejects_swapped_or_stale_evidence() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = setup(root)?;
    let req = request(&book, root, Task::Review, Audience::Character("Ada".into()))?;
    let shown = req.preview(root)?;
    let support = shown
        .sections
        .iter()
        .position(|s| s.text.contains(ADA))
        .unwrap();
    let reply = serde_json::json!({"findings":[{"quote":"Source passage","advice":"Check the implication.",
        "support":{"section":support + 1,"quote":ADA}}]});
    let (_, notes) = req.accept_feedback(root, &shown, &reply.to_string())?;
    assert_eq!(notes.len(), 1);
    assert!(notes[0].support.as_ref().unwrap().contains(ADA));
    for bad in [
        serde_json::json!({"findings":[{"quote":"not in passage","advice":"Check."}]}),
        serde_json::json!({"findings":[{"quote":"Source passage","advice":"Check.","support":{"section":999,"quote":ADA}}]}),
        serde_json::json!({"findings":[{"quote":"Source passage","advice":"Check.","support":{"section":support + 1,"quote":JO}}]}),
    ] {
        assert!(req.accept_feedback(root, &shown, &bad.to_string()).is_err());
    }
    let mut swapped = req.clone();
    swapped.options.audience = Audience::Character("Jo".into());
    assert!(
        swapped
            .accept_feedback(root, &shown, &reply.to_string())
            .is_err()
    );
    let mut other_task = req.clone();
    other_task.options.task = Task::Style;
    assert!(
        other_task
            .accept_feedback(root, &shown, &reply.to_string())
            .is_err()
    );
    let source = root.join(book.scenes[1].path());
    fs::write(source, "Changed evidence.")?;
    assert!(
        req.accept_feedback(root, &shown, &reply.to_string())
            .is_err()
    );
    Ok(())
}
