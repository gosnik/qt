use anyhow::Result;
use qt_novel::{
    Book, EmotionRule, PassageContract, Reader, ReaderPage, ReadingRoute, ReviewMode,
    StoryStructure, Viewpoint, export_interactive_html, export_reader_package,
    export_route_markdown,
};
use std::{fs, path::Path};

fn emotion(character: &str, entry: &str, exit: &str) -> EmotionRule {
    EmotionRule {
        character: character.into(),
        entry: entry.into(),
        exit: exit.into(),
    }
}

fn fixture(root: &Path) -> Result<Reader> {
    let mut book = Book::create(root, "Emotional crossing")?;
    book.scenes.clear();
    for id in ["start", "left", "right", "merge", "end"] {
        book.scenes.push(qt_novel::Scene {
            id: id.into(),
            title: id.into(),
            ..Default::default()
        });
        fs::write(
            root.join(format!("manuscript/{id}.md")),
            format!("{id} prose"),
        )?;
    }
    book.save(root)?;
    let mut graph = StoryStructure::default();
    graph.set_entry("start");
    for (from, label, to) in [
        ("start", "Left", "left"),
        ("start", "Right", "right"),
        ("left", "Merge", "merge"),
        ("right", "Merge", "merge"),
        ("merge", "Loop", "left"),
        ("merge", "Finish", "end"),
    ] {
        graph.add_choice(from, label, to)?;
    }
    graph.toggle_ending("end")?;
    graph.save(root)?;
    let reader = Reader::load(root)?;
    for (path, pov, emotions) in [
        (
            vec![],
            "Ada",
            vec![
                emotion("Ada", "", "PrivateReady"),
                emotion("Kit", "", "PrivateCurious"),
            ],
        ),
        (
            vec!["Left"],
            "Ada",
            vec![emotion("Ada", "PrivateReady", "PrivateCalm")],
        ),
        (
            vec!["Right"],
            "Ada",
            vec![emotion("Ada", "PrivateReady", "PrivateAngry")],
        ),
        (
            vec!["Left", "Merge"],
            "Kit",
            vec![
                emotion("Ada", "PrivateCalm", "PrivateRelieved"),
                emotion("Kit", "PrivateCurious", "PrivateFocused"),
            ],
        ),
        (
            vec!["Left", "Merge", "Finish"],
            "Mara",
            vec![emotion("Mara", "PrivateCertain", "")],
        ),
    ] {
        let route = route(&reader, &path);
        let pin = reader.passage_contract(root, &route)?.pin();
        reader.save_passage_contract(
            root,
            &route,
            &pin,
            Some(PassageContract {
                pov: pov.into(),
                emotions,
                ..Default::default()
            }),
        )?;
    }
    Ok(reader)
}

fn route(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
            panic!("expected a scene");
        };
        route.follow(
            choices
                .iter()
                .find(|choice| choice.label == *label)
                .unwrap(),
        );
    }
    route
}

#[test]
fn emotions_follow_each_character_and_actual_visit_across_branches_and_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let reader = fixture(root)?;
    let right = route(&reader, &["Right", "Merge"]);
    right.save(root, "right")?;
    let mut left = route(&reader, &["Left", "Merge"]);
    let review = reader.passage_contract(root, &left)?;
    let check = review.checks.last().unwrap();
    assert!(check.satisfied());
    let ada = check
        .emotions
        .iter()
        .find(|e| e.character == "Ada")
        .unwrap();
    assert_eq!(
        (&*ada.expected, ada.actual.as_deref(), ada.from_visit),
        ("PrivateCalm", Some("PrivateCalm"), Some(2))
    );
    assert_eq!(ada.exit, "PrivateRelieved");
    let kit = check
        .emotions
        .iter()
        .find(|e| e.character == "Kit")
        .unwrap();
    assert_eq!(
        (kit.actual.as_deref(), kit.from_visit),
        (Some("PrivateCurious"), Some(1))
    );

    let compared = reader.convergence(root, &left, "right", &Viewpoint::Reader)?;
    let [current, saved] = compared.contract.unwrap();
    assert!(current[0].satisfied());
    assert!(!saved[0].satisfied());
    let ada = saved[0]
        .emotions
        .iter()
        .find(|e| e.character == "Ada")
        .unwrap();
    assert_eq!(
        (ada.actual.as_deref(), ada.from_visit),
        (Some("PrivateAngry"), Some(2))
    );
    assert!(
        saved[0]
            .emotions
            .iter()
            .any(|e| e.character == "Kit" && e.actual.as_deref() == Some("PrivateCurious"))
    );

    let ReaderPage::Scene { choices, .. } = reader.route_page(&left) else {
        panic!()
    };
    left.follow(choices.iter().find(|c| c.label == "Loop").unwrap());
    let ReaderPage::Scene { choices, .. } = reader.route_page(&left) else {
        panic!()
    };
    left.follow(choices.iter().find(|c| c.label == "Merge").unwrap());
    let review = reader.passage_contract(root, &left)?;
    assert_eq!(review.checks.len(), 2);
    assert!(!review.checks[1].satisfied());
    let ada = review.checks[1]
        .emotions
        .iter()
        .find(|e| e.character == "Ada")
        .unwrap();
    assert_eq!(
        (ada.actual.as_deref(), ada.from_visit),
        (Some("PrivateCalm"), Some(4))
    );
    let kit = review.checks[1]
        .emotions
        .iter()
        .find(|e| e.character == "Kit")
        .unwrap();
    assert_eq!(
        (kit.actual.as_deref(), kit.from_visit),
        (Some("PrivateFocused"), Some(3))
    );
    left.back();
    left.back();
    assert!(reader.passage_contract(root, &left)?.checks[0].satisfied());

    let missing = route(&reader, &["Left", "Merge", "Finish"]);
    let check = reader
        .passage_contract(root, &missing)?
        .checks
        .pop()
        .unwrap();
    assert!(!check.satisfied());
    let mara = &check.emotions[0];
    assert_eq!(
        (&*mara.character, mara.actual.as_deref(), mara.from_visit),
        ("Mara", None, None)
    );

    let runs = reader.playtests(root, 12)?;
    for run in &runs {
        for visit in &run.visits {
            if visit.scene == "merge" {
                let check = visit.contract.as_ref().unwrap();
                let ada = check
                    .emotions
                    .iter()
                    .find(|e| e.character == "Ada")
                    .unwrap();
                assert!(matches!(
                    ada.actual.as_deref(),
                    Some("PrivateCalm" | "PrivateAngry")
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn emotional_guidance_stays_out_of_reader_and_model_outputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let reader = fixture(root)?;
    let left = route(&reader, &["Left", "Merge"]);
    let prompt = reader
        .prepare_review(root, &left, ReviewMode::Branch)?
        .prompt()
        .to_owned();
    let output = tempfile::tempdir()?;
    let out = output.path();
    export_route_markdown(root, &left, &out.join("route.md"))?;
    export_interactive_html(root, "crossing", &out.join("reader.html"))?;
    export_reader_package(root, "crossing", &out.join("package"))?;
    for text in [
        prompt,
        fs::read_to_string(out.join("route.md"))?,
        fs::read_to_string(out.join("reader.html"))?,
        fs::read_to_string(out.join("package/reader-package.json"))?,
    ] {
        assert!(
            !text.contains("PrivateReady")
                && !text.contains("PrivateCalm")
                && !text.contains("PrivateAngry")
                && !text.contains("PrivateCurious")
                && !text.contains("PrivateRelieved")
                && !text.contains("PrivateFocused")
                && !text.contains("PrivateCertain"),
            "{text}"
        );
    }
    Ok(())
}
