use anyhow::{Context, Result};
use qt_novel::{Book, Choice, Reader, ReaderPage, ReadingRoute, ReviewDecision, ReviewMode, Scene};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn ferry(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "The ferry")?;
    book.scenes.clear();
    for id in ["pier", "locker", "hearing", "truth", "fog"] {
        book.scenes.push(Scene {
            id: id.into(),
            title: id.into(),
            ..Default::default()
        });
        fs::write(root.join(format!("manuscript/{id}.md")), id)?;
    }
    book.save(root)?;
    fs::write(
        root.join("story/structure.json"),
        include_str!("fixtures/ferry.json"),
    )?;
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "notes": [],
            "entities": [
                {"id": "mara", "name": "Mara", "kind": "character"},
                {"id": "jo", "name": "Jo", "kind": "character"}
            ],
            "relationships": []
        }))?,
    )?;
    Ok(book)
}

fn options(reader: &Reader, route: &ReadingRoute) -> Vec<Choice> {
    let ReaderPage::Scene { choices, .. } = reader.route_page(route) else {
        panic!("missing scene")
    };
    choices
}

fn take(reader: &Reader, route: &mut ReadingRoute, label: &str) {
    let choices = options(reader, route);
    route.follow(choices.iter().find(|choice| choice.label == label).unwrap());
}

fn route(reader: &Reader, labels: &[&str]) -> ReadingRoute {
    let mut route = reader.route().unwrap();
    for label in labels {
        take(reader, &mut route, label);
    }
    route
}

fn finding(
    reader: &Reader,
    root: &Path,
    route: &ReadingRoute,
    replacement: Option<&str>,
) -> Result<qt_novel::ReviewedFinding> {
    let review = reader.prepare_review(root, route, ReviewMode::Continuity)?;
    let reply = json!({"findings": [{
        "visit": 2,
        "scene": "locker",
        "quote": "locker",
        "advice": "Make the discovery carry a consequence.",
        "replacement": replacement,
    }]});
    Ok(review.parse(&reply.to_string())?.remove(0))
}

fn approve(
    root: &Path,
    finding: &qt_novel::ReviewedFinding,
    decision: ReviewDecision,
) -> Result<()> {
    qt_novel::with_book_lock(root, |root| finding.approve(root, decision))
}

#[test]
fn reviews_send_only_the_selected_route_and_reject_bad_citations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let reader = Reader::load(root)?;
    let locker_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );
    let silent_route = route(&reader, &["Stay silent", "Sail away"]);

    let locker = reader.prepare_review(root, &locker_route, ReviewMode::Mystery)?;
    let silent = reader.prepare_review(root, &silent_route, ReviewMode::Mystery)?;
    assert!(locker.prompt().contains("\"scene\": \"locker\""));
    assert!(locker.prompt().contains("\"scene\": \"truth\""));
    assert!(!locker.prompt().contains("\"scene\": \"fog\""));
    assert!(silent.prompt().contains("\"scene\": \"fog\""));
    assert!(!silent.prompt().contains("\"scene\": \"locker\""));

    let wrong_visit = json!({"findings": [{
        "visit": 2, "scene": "pier", "quote": "pier", "advice": "No."
    }]});
    assert!(locker.parse(&wrong_visit.to_string()).is_err());
    let wrong_quote = json!({"findings": [{
        "visit": 2, "scene": "locker", "quote": "invented", "advice": "No."
    }]});
    assert!(locker.parse(&wrong_quote.to_string()).is_err());
    Ok(())
}

#[test]
fn review_approvals_reject_stale_prose_and_notebook() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let reader = Reader::load(root)?;
    let review_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );

    let unchanged = finding(&reader, root, &review_route, Some("locker"))?;
    assert!(unchanged.replacement().is_none());
    assert!(approve(root, &unchanged, ReviewDecision::Replace).is_err());
    let pending = reader.prepare_review(root, &review_route, ReviewMode::Dialogue)?;
    let stale_prose = finding(&reader, root, &review_route, Some("A new page."))?;
    fs::write(root.join("manuscript/locker.md"), "changed locker")?;
    assert!(pending.verify(root).is_err());
    assert!(
        approve(root, &stale_prose, ReviewDecision::Replace)
            .unwrap_err()
            .to_string()
            .contains("changed")
    );

    let reader = Reader::load(root)?;
    let review_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );
    let stale_notes = finding(&reader, root, &review_route, None)?;
    fs::write(
        root.join("story/notes.json"),
        "{\"schema\":1,\"notes\":[],\"entities\":[],\"relationships\":[]}",
    )?;
    assert!(
        approve(
            root,
            &stale_notes,
            ReviewDecision::Fact {
                subject: "Mara".into(),
                attribute: "resolve".into(),
                claim: "will testify".into(),
            }
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn approved_replacements_and_notebook_proposals_are_separate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let reader = Reader::load(root)?;
    let review_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );

    let replacement = finding(
        &reader,
        root,
        &review_route,
        Some("The locker holds a copied logbook."),
    )?;
    approve(root, &replacement, ReviewDecision::Replace)?;
    assert_eq!(
        fs::read_to_string(root.join("manuscript/locker.md"))?,
        "The locker holds a copied logbook."
    );

    let reader = Reader::load(root)?;
    let review_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );
    let fact = finding(&reader, root, &review_route, None)?;
    approve(
        root,
        &fact,
        ReviewDecision::Fact {
            subject: "@mara".into(),
            attribute: "intent".into(),
            claim: "will protect Jo".into(),
        },
    )?;
    let reader = Reader::load(root)?;
    let review_route = route(
        &reader,
        &["Search the locker", "Share the page", "Clear Jo"],
    );
    let relationship = finding(&reader, root, &review_route, None)?;
    approve(
        root,
        &relationship,
        ReviewDecision::Relationship {
            from: "mara".into(),
            label: "protects".into(),
            to: "jo".into(),
        },
    )?;

    let notebook: Value = serde_json::from_slice(&fs::read(root.join("story/notes.json"))?)?;
    assert_eq!(notebook["notes"][0]["state"], "proposed");
    assert_eq!(notebook["notes"][0]["subject_id"], "mara");
    assert_eq!(notebook["relationships"][0]["state"], "proposed");
    assert_eq!(notebook["relationships"][0]["from"], "mara");
    assert_eq!(notebook["relationships"][0]["to"], "jo");
    Ok(())
}

#[test]
fn reviewed_replacement_preserves_a_restorable_preimage_only_after_validation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let initial = Book::list_snapshots(root)?.len();
    let reader = Reader::load(root)?;
    let path = route(&reader, &["Search the locker"]);
    let stale = finding(&reader, root, &path, Some("the sealed locker"))?;
    fs::write(root.join("manuscript/locker.md"), "locker locker")?;
    assert!(approve(root, &stale, ReviewDecision::Replace).is_err());
    assert_eq!(Book::list_snapshots(root)?.len(), initial);

    let reader = Reader::load(root)?;
    let path = route(&reader, &["Search the locker"]);
    let ambiguous = finding(&reader, root, &path, Some("the sealed locker"))?;
    assert!(approve(root, &ambiguous, ReviewDecision::Replace).is_err());
    assert_eq!(Book::list_snapshots(root)?.len(), initial);
    assert_eq!(
        fs::read(root.join("manuscript/locker.md"))?,
        b"locker locker"
    );

    fs::write(root.join("manuscript/locker.md"), "locker")?;
    let reader = Reader::load(root)?;
    let path = route(&reader, &["Search the locker"]);
    let finding = finding(&reader, root, &path, Some("the sealed locker"))?;
    approve(root, &finding, ReviewDecision::Replace)?;
    let snapshots = Book::list_snapshots(root)?;
    assert_eq!(snapshots.len(), initial + 1);
    let snapshot = snapshots
        .iter()
        .find(|s| s.label == "before-review-replacement")
        .context("Missing replacement recovery version")?;
    assert_eq!(
        fs::read(root.join("manuscript/locker.md"))?,
        b"the sealed locker"
    );
    Book::restore_snapshot(root, &snapshot.id)?;
    assert_eq!(fs::read(root.join("manuscript/locker.md"))?, b"locker");
    Ok(())
}

#[test]
fn every_mode_preserves_visits_without_other_choices_or_notebook_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    fs::write(
        root.join("story/notes.json"),
        r#"{"notes":[{"claim":"private ledger"}]}"#,
    )?;
    fs::write(root.join("manuscript/truth.md"), "secret ending")?;
    fs::write(root.join("manuscript/hearing.md"), "ababa")?;
    let reader = Reader::load(root)?;
    let path = route(
        &reader,
        &["Search the locker", "Share the page", "Retract the claim"],
    );
    qt_novel::writer_profile::save(
        root,
        None,
        qt_novel::writer_profile::Profile {
            preserve: "Short exchanges".into(),
            ..Default::default()
        },
    )?;
    for mode in ReviewMode::ALL {
        let review = if mode == ReviewMode::Style {
            reader.prepare_scoped_review(root, &path, mode, true)?
        } else {
            reader.prepare_review(root, &path, mode)?
        };
        let input: Value = serde_json::from_str(review.prompt())?;
        assert_eq!(input["visits"][2]["scene"], "hearing");
        assert!(input["visits"][2]["markdown"].is_string());
        assert_eq!(input["visits"][3]["same_text_as_visit"], 3);
        assert!(input["visits"][3].get("markdown").is_none());
        assert_eq!(input["visits"][3]["scene"], "hearing");
        assert_eq!(input["visits"][3]["via"], "Retract the claim");
        for hidden in [
            "private ledger",
            "secret ending",
            "Stay silent",
            "Accuse Jo",
            "Clear Jo",
        ] {
            assert!(!review.prompt().contains(hidden));
            assert!(!review.preview().contains(hidden));
        }
        let reply = if matches!(mode, ReviewMode::Style | ReviewMode::Narrative) {
            json!({"findings":[{"visit":4,"scene":"hearing","quote":"aba","advice":"Clarify the return.",
                "earlier":{"visit":3,"scene":"hearing","quote":"aba"},
                "guidance": if mode == ReviewMode::Style { Some("Short exchanges") } else { None }
            }]})
        } else {
            json!({"findings":[{"visit":4,"scene":"hearing","quote":"aba","advice":"Clarify the return.","replacement":"changed"}]})
        };
        let mut reply = reply;
        if mode == ReviewMode::Narrative {
            reply["findings"][0]
                .as_object_mut()
                .unwrap()
                .remove("guidance");
        }
        let finding = review.parse(&reply.to_string())?.remove(0);
        if matches!(mode, ReviewMode::Style | ReviewMode::Narrative) {
            reply["findings"][0]["replacement"] = json!("changed");
            assert!(review.parse(&reply.to_string()).is_err());
        }
        assert!(finding.report().contains("Retract the claim"));
        assert!(approve(root, &finding, ReviewDecision::Replace).is_err());
        assert_eq!(
            fs::read_to_string(root.join("manuscript/hearing.md"))?,
            "ababa"
        );
        assert!(review.parse(r#"{"findings":[],"apply":true}"#).is_err());
    }
    Ok(())
}

#[test]
fn style_is_opt_in_scoped_and_rechecked_without_changing_route_evidence() -> Result<()> {
    use qt_novel::writer_profile::{Profile, save};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let reader = Reader::load(root)?;
    let path = route(&reader, &[]);
    let mode = ReviewMode::Dialogue;
    let plain = reader.prepare_review(root, &path, mode)?;
    let first = save(
        root,
        None,
        Profile {
            preserve: "Short exchanges".into(),
            ..Default::default()
        },
    )?;
    let styled = reader.prepare_scoped_review(root, &path, mode, true)?;
    let mut payload: Value = serde_json::from_str(styled.prompt())?;
    assert_eq!(
        payload.as_object_mut().unwrap().remove("writer_style"),
        Some(json!(first.guidance()))
    );
    assert_eq!(payload, serde_json::from_str::<Value>(plain.prompt())?);
    assert!(styled.preview().contains(&first.guidance()));
    assert!(
        reader
            .prepare_scoped_review(root, &path, ReviewMode::Continuity, true)
            .is_err()
    );
    save(
        root,
        Some(&first),
        Profile {
            avoid: "Tags".into(),
            ..Default::default()
        },
    )?;
    assert!(styled.verify(root).is_err());
    plain.verify(root)?;
    Ok(())
}

#[test]
fn narrative_and_style_require_exact_ordered_citations_and_guidance() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut book = ferry(root)?;
    book.scenes
        .iter_mut()
        .find(|s| s.id == "hearing")
        .unwrap()
        .pov = "Mara".into();
    book.save(root)?;
    qt_novel::writer_profile::save(
        root,
        None,
        qt_novel::writer_profile::Profile {
            preserve: "Short exchanges".into(),
            avoid: "Dialogue tags".into(),
            ..Default::default()
        },
    )?;
    let reader = Reader::load(root)?;
    let path = route(
        &reader,
        &["Search the locker", "Share the page", "Retract the claim"],
    );
    let review = reader.prepare_scoped_review(root, &path, ReviewMode::Style, true)?;
    let local = review.local_style().unwrap();
    assert!(local.contains("Mara"));
    assert!(local.contains("4"));
    assert!(local.to_lowercase().contains("limit"));
    assert!(!review.prompt().contains("Mara"));
    let valid = json!({"findings":[{"visit":4,"scene":"hearing","quote":"hearing","advice":"Compare the return.",
        "earlier":{"visit":3,"scene":"hearing","quote":"hearing"},"guidance":"Short exchanges"}]});
    let finding = review.parse(&valid.to_string())?.remove(0);
    assert!(approve(root, &finding, ReviewDecision::Replace).is_err());
    for (field, value) in [
        (
            "earlier",
            json!({"visit":4,"scene":"hearing","quote":"hearing"}),
        ),
        (
            "earlier",
            json!({"visit":3,"scene":"locker","quote":"hearing"}),
        ),
        (
            "earlier",
            json!({"visit":3,"scene":"hearing","quote":"invented"}),
        ),
        ("guidance", json!("invented guidance")),
        ("replacement", json!("changed")),
    ] {
        let mut invalid = valid.clone();
        invalid["findings"][0][field] = value;
        assert!(review.parse(&invalid.to_string()).is_err());
    }
    let mut missing = valid.clone();
    missing["findings"][0]
        .as_object_mut()
        .unwrap()
        .remove("guidance");
    assert!(review.parse(&missing.to_string()).is_err());
    missing = valid.clone();
    missing["findings"][0]
        .as_object_mut()
        .unwrap()
        .remove("earlier");
    assert!(review.parse(&missing.to_string()).is_err());
    fs::write(root.join("manuscript/hearing.md"), "changed hearing")?;
    assert!(review.verify(root).is_err());
    Ok(())
}

#[test]
fn narrative_single_visit_omits_comparison_and_style_revision_is_scoped() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    ferry(root)?;
    let first = qt_novel::writer_profile::save(
        root,
        None,
        qt_novel::writer_profile::Profile {
            preserve: "Short exchanges".into(),
            ..Default::default()
        },
    )?;
    let reader = Reader::load(root)?;
    let path = route(&reader, &[]);
    let narrative = reader.prepare_review(root, &path, ReviewMode::Narrative)?;
    let styled = reader.prepare_scoped_review(root, &path, ReviewMode::Style, true)?;
    let reply = json!({"findings":[{"visit":1,"scene":"pier","quote":"pier","advice":"Preserve the opening."}]});
    assert!(narrative.parse(&reply.to_string()).is_ok());
    let mut invalid = reply.clone();
    invalid["findings"][0]["earlier"] = json!({"visit":1,"scene":"pier","quote":"pier"});
    assert!(narrative.parse(&invalid.to_string()).is_err());
    qt_novel::writer_profile::save(
        root,
        Some(&first),
        qt_novel::writer_profile::Profile {
            avoid: "Tags".into(),
            ..Default::default()
        },
    )?;
    assert!(styled.verify(root).is_err());
    narrative.verify(root)?;
    Ok(())
}
