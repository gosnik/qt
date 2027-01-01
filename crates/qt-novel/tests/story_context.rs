use anyhow::Result;
use qt_novel::{
    Book, TwineDraft, TwineRecovery, TwineRouteClaim, TwineRouteEvidence, TwineRouteMemory,
    TwineRoutePin, TwineRouteRecord, TwineSource,
    memory_library::{Anchor, Entry, Kind, Library, save as save_library},
    story_context::{Options, Request, Task},
    writer_profile::digest,
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

fn request(path: &str, prose: &str) -> Request {
    Request {
        options: Options {
            task: Task::Continue,
            summaries: true,
            examples: true,
            facts: true,
            query: "needle".into(),
            ..Default::default()
        },
        path: path.into(),
        prose: prose.into(),
        span: None,
        context_window: 32 * 1024,
        output_reserve: 1024,
    }
}

fn write(root: &Path, path: &Path, prose: &str) -> Result<()> {
    fs::write(root.join(path), prose)?;
    Ok(())
}

fn linear_fixture(root: &Path) -> Result<Book> {
    let mut book = Book::create(root, "Long context")?;
    for title in ["Signal", "Crossing", "Revelation", "Aftermath"] {
        book.add_scene(root, title)?;
    }
    let prose = [
        "Mara finds the needle in the harbor wall.",
        "Mara keeps the needle secret while crossing the bridge.",
        "At dawn Mara waits beside the gate.",
        "FUTURE-REVEAL-NEEDLE says the harbor master forged the signal.",
        "The ending returns to the quiet harbor.",
    ];
    for (scene, prose) in book.scenes.iter().zip(prose) {
        write(root, &scene.path(), prose)?;
    }
    fs::write(
        root.join("story/notes.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "notes": [
                {
                    "id": "reader-needle", "kind": "fact", "claim": "READER-NEEDLE-FACT",
                    "state": "approved", "sources": [{"scene": "scene-001"}],
                    "reader_at": ["scene-001"]
                },
                {
                    "id": "mara-needle", "kind": "fact", "claim": "MARA-NEEDLE-FACT",
                    "state": "approved", "sources": [{"scene": "scene-001"}],
                    "known_by": [{"character": "Mara", "scene": "scene-001"}]
                }
            ]
        }))?,
    )?;
    let future = &book.scenes[3];
    let future_prose = prose[3];
    save_library(
        root,
        &Library::default(),
        Library {
            entries: vec![
                Entry {
                    decisions: vec![],
                    kind: Kind::Scene,
                    label: "Future summary".into(),
                    text: "FUTURE-REVEAL-NEEDLE summary".into(),
                    sources: vec![Anchor {
                        scene: future.id.clone(),
                        digest: digest(future_prose),
                        span: None,
                    }],
                    reveal: future.id.clone(),
                },
                Entry {
                    decisions: vec![],
                    kind: Kind::Example,
                    label: "Future example".into(),
                    text: future_prose.into(),
                    sources: vec![Anchor {
                        scene: future.id.clone(),
                        digest: digest(future_prose),
                        span: Some([0, future_prose.chars().count()]),
                    }],
                    reveal: future.id.clone(),
                },
            ],
            ..Default::default()
        },
    )?;
    Ok(book)
}

fn joined(preview: &qt_novel::story_context::Preview) -> String {
    preview
        .sections
        .iter()
        .map(|section| section.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn approved_twine_route_memory_stays_out_of_linear_context_and_publication() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let book = linear_fixture(root)?;
    let scene = &book.scenes[2];
    let prose = scene.read(root)?;
    let secret_property = "TWINE-PRIVATE-PROPERTY";
    let secret_value = "TWINE-PRIVATE-VALUE";

    // Use a real Harlowe source/recovery record, but a deliberately synthetic
    // reviewed route fingerprint. Route claims are intentionally independent
    // of the linear manuscript ledger and its publication projections.
    let twee = root.join("bracken.twee");
    fs::write(&twee, include_str!("fixtures/harlowe-roundtrip.twee"))?;
    let source = TwineSource::open(&twee)?;
    let draft = TwineDraft {
        source: Arc::new(source),
        path: twee,
        selected: 0,
        edits: BTreeMap::new(),
        exported: None,
    };
    let review = draft.source.review_harlowe(&draft.path, &draft.edits)?;
    let revision = draft.route_revision(&review)?;
    let recovery_root = root.join("story-memory");
    fs::create_dir_all(&recovery_root)?;
    let clear = |content: &str| {
        assert!(!content.contains(secret_property) && !content.contains(secret_value));
    };
    let recovery = TwineRecovery::open(&recovery_root, root, "story-memory-test")?;
    let record = TwineRouteRecord {
        pin: TwineRoutePin {
            revision,
            sequence: "b".repeat(64),
        },
        evidence: Some(TwineRouteEvidence {
            visit: 0,
            state: 0,
            span: [0, 1],
            passage: "c".repeat(64),
            quote: "d".repeat(64),
        }),
    };
    let matched = TwineRouteMemory {
        record,
        claim: None,
    };
    let pending = TwineRouteMemory {
        claim: Some(TwineRouteClaim {
            property: secret_property.into(),
            value: secret_value.into(),
            approved: false,
        }),
        ..matched.clone()
    };
    let mut approved = pending.clone();
    approved.claim.as_mut().unwrap().approved = true;
    recovery.update_route_record(&draft, None, Some(&matched.record))?;
    recovery.update_route_memory(&draft, Some(&matched), Some(&pending))?;
    recovery.update_route_memory(&draft, Some(&pending), Some(&approved))?;
    drop(recovery);
    let recovery = TwineRecovery::open(&recovery_root, root, "story-memory-test")?;
    assert_eq!(recovery.route_memory(&draft)?.as_ref(), Some(&approved));
    assert!(
        qt_novel::story_ledger::open(root, &book)?
            .items()
            .is_empty()
    );

    use qt_novel::story_ledger::Audience;
    for (audience, fact) in [
        (Audience::Reader, "READER-NEEDLE-FACT"),
        (Audience::Character("Mara".into()), "MARA-NEEDLE-FACT"),
    ] {
        let mut req = request(scene.path().to_str().unwrap(), &prose);
        req.options.audience = audience;
        let preview = req.preview(root)?;
        req.verify(root, &preview)?;
        assert!(preview.prompt.contains(fact));
        clear(&preview.prompt);
        clear(&joined(&preview));
    }
    let output = root.join("reader");
    qt_novel::export_reader_package(root, "scene-001", &output)?;
    let package = fs::read_to_string(output.join("reader-package.json"))?;
    assert!(package.contains("scene-001"));
    clear(&package);
    let mut files = Vec::new();
    for file in fs::read_dir(output.join("manuscript"))? {
        let text = fs::read_to_string(file?.path())?;
        clear(&text);
        files.push(text);
    }
    assert!(files.contains(&prose));
    let html_path = root.join("story.html");
    qt_novel::export_interactive_html(root, "scene-001", &html_path)?;
    let html = fs::read_to_string(html_path)?;
    assert!(html.contains("Mara waits beside the gate"));
    clear(&html);
    let published = root.join("pier.html");
    draft
        .source
        .export_harlowe_html(&draft.path, &published, &draft.edits, &review)?;
    let html = fs::read_to_string(&published)?;
    assert!(html.contains("The fog takes the pier."));
    clear(&html);
    assert_eq!(
        TwineSource::open(&published)?.metadata()["ifid"],
        draft.source.metadata()["ifid"]
    );
    assert_eq!(recovery.route_memory(&draft)?, Some(approved));
    Ok(())
}

#[test]
fn linear_context_filters_future_matches_and_scopes_facts_by_viewpoint() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let book = linear_fixture(root)?;
    let current = &book.scenes[2];
    let prose = fs::read_to_string(root.join(current.path()))?;

    let reader =
        request(current.path().to_str().expect("UTF-8 fixture path"), &prose).preview(root)?;
    let reader_text = joined(&reader);
    assert!(reader_text.contains("READER-NEEDLE-FACT"));
    assert!(!reader_text.contains("MARA-NEEDLE-FACT"));
    assert!(reader_text.contains("Mara keeps the needle secret"));
    assert!(!reader_text.contains("FUTURE-REVEAL-NEEDLE"));
    assert_eq!(reader.library_revision, Some(1));
    assert!(reader.scope.contains("Reader"));

    let mut character_request =
        request(current.path().to_str().expect("UTF-8 fixture path"), &prose);
    character_request.options.audience = qt_novel::story_ledger::Audience::Character("Mara".into());
    let character = character_request.preview(root)?;
    let character_text = joined(&character);
    assert!(character_text.contains("MARA-NEEDLE-FACT"));
    assert!(!character_text.contains("READER-NEEDLE-FACT"));
    assert!(!character_text.contains("Mara keeps the needle secret"));
    assert!(!character_text.contains("FUTURE-REVEAL-NEEDLE"));
    assert_eq!(character.library_revision, None);
    assert!(character.scope.contains("Mara"));
    Ok(())
}

#[test]
fn context_rejects_stale_working_prose_and_required_budget_overflow() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let book = linear_fixture(root)?;
    let current = &book.scenes[2];
    let path = current.path();
    let prose = fs::read_to_string(root.join(&path))?;
    let stale_request = request(path.to_str().expect("UTF-8 fixture path"), &prose);
    let preview = stale_request.preview(root)?;
    write(root, &path, "An edited working scene.")?;
    assert!(stale_request.verify(root, &preview).is_err());

    let too_large = "x".repeat(2_000);
    write(root, &path, &too_large)?;
    let mut constrained = request(path.to_str().expect("UTF-8 fixture path"), &too_large);
    constrained.context_window = 1_024;
    constrained.output_reserve = 1;
    assert!(constrained.preview(root).is_err());
    Ok(())
}

#[test]
fn plain_markdown_context_needs_no_manuscript_metadata_or_style_profile() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    fs::write(root.join("draft.md"), "A standalone working passage.")?;

    let plain = request("draft.md", "A standalone working passage.").preview(root)?;
    assert_eq!(plain.scope, "Selected Markdown only");
    assert!(!root.join("novel.json").exists());
    assert!(!root.join(".qt").exists());

    let mut style = request("draft.md", "A standalone working passage.");
    style.options.style = true;
    assert!(style.preview(root).is_err());
    assert!(!root.join("novel.json").exists());
    assert!(!root.join(".qt").exists());
    Ok(())
}

#[test]
fn long_prefix_filters_before_retrieval_and_never_truncates_required_text() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let mut book = Book::create(root, "Long manuscript")?;
    book.scenes.clear();
    for i in 0..256 {
        let scene = qt_novel::Scene {
            id: format!("water-{i:03}"),
            title: format!("Visit {i}"),
            ..Default::default()
        };
        let prose = format!(
            "Chapter {i} held a needle. {}\n",
            "Beyond the dunes. ".repeat(50)
        );
        write(root, &scene.path(), &prose)?;
        book.scenes.push(scene);
    }
    book.save(root)?;
    let scene = &book.scenes[200];
    let prose = scene.read(root)?;
    let mut req = request(scene.path().to_str().unwrap(), &prose);
    req.context_window = 5400;
    let preview = req.preview(root)?;
    assert_eq!(preview.sections[0].text, prose);
    assert!(preview.estimated_input <= preview.input_limit);
    assert!(preview.omitted > 0);
    assert!(preview.prompt.contains("Chapter 199 held"));
    assert!(!preview.prompt.contains("Chapter 201 held"));
    let included = preview
        .sections
        .iter()
        .find(|s| s.kind == "Earlier passage")
        .unwrap();
    write(root, &included.sources[0].path, "An edited passage.")?;
    assert!(req.verify(root, &preview).is_err());
    Ok(())
}

#[test]
fn a_partial_scene_does_not_reveal_its_ending_or_future_canon() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let scene = &book.scenes[0];
    let mut req = request(scene.path().to_str().unwrap(), "Mara");
    req.span = Some([0, 4]);
    let partial = req.preview(root)?;
    assert!(!partial.prompt.contains("READER-NEEDLE-FACT"));
    assert!(!partial.prompt.contains("harbor wall"));
    assert_eq!(
        partial.scope,
        "Scene scene-001 · Reader · before this scene"
    );
    Ok(())
}

#[test]
fn later_style_sources_do_not_authorize_earlier_reader_retrieval() -> Result<()> {
    use qt_novel::writer_profile::{self, Evidence, Profile};
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let book = linear_fixture(root)?;
    let later = &book.scenes[3];
    let fingerprint = digest(&later.read(root)?);
    writer_profile::save(
        root,
        None,
        Profile {
            preserve: "FUTURE-STYLE-SECRET".into(),
            sources: vec![Evidence {
                path: later.path(),
                digest: fingerprint.clone(),
                document_digest: fingerprint,
                ..Default::default()
            }],
            ..Default::default()
        },
    )?;
    let current = &book.scenes[2];
    let mut req = request(current.path().to_str().unwrap(), &current.read(root)?);
    req.options.style = true;
    req.options.semantic = true;
    let refused = req.preview(root).unwrap_err().to_string();
    assert!(refused.contains("Writer Style is unavailable") && !refused.contains("FUTURE"));
    req.options.style = false;
    let earlier = req.preview(root)?;
    assert!(!earlier.prompt.contains("FUTURE"));
    assert!(!earlier.depends_on(&later.path()));
    assert!(
        earlier
            .review
            .unwrap()
            .passages()
            .iter()
            .all(|part| !part.text.contains("FUTURE"))
    );
    // This is a disclosure restriction, not an invalid profile.
    let mut after = request(later.path().to_str().unwrap(), &later.read(root)?);
    after.options.style = true;
    assert!(after.preview(root)?.prompt.contains("FUTURE-STYLE-SECRET"));
    Ok(())
}

#[test]
fn stale_style_evidence_requires_reapproval_and_optional_removal_is_reproducible() -> Result<()> {
    use qt_novel::writer_profile::{self, Evidence, Profile};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let first = &book.scenes[0];
    let fingerprint = digest(&first.read(root)?);
    writer_profile::save(
        root,
        None,
        Profile {
            preserve: "Prefer brief reactions.".into(),
            sources: vec![Evidence {
                path: first.path(),
                digest: fingerprint.clone(),
                document_digest: fingerprint,
                ..Default::default()
            }],
            ..Default::default()
        },
    )?;
    let current = &book.scenes[2];
    let mut req = request(current.path().to_str().unwrap(), &current.read(root)?);
    req.options.style = true;
    let shown = req.preview(root)?;
    assert!(shown.depends_on(&first.path()));
    assert!(shown.prompt.contains("Prefer brief reactions."));
    let fact = shown
        .sections
        .iter()
        .find(|s| s.kind == "Disclosed fact")
        .unwrap();
    req.options.excluded.insert(fact.key());
    let revised = req.preview(root)?;
    assert!(!revised.prompt.contains(&fact.text));
    req.verify(root, &revised)?;
    write(root, &first.path(), "Changed the first scene.")?;
    assert!(req.verify(root, &revised).is_err());
    assert!(req.preview(root).is_err());
    req.options.style = false;
    assert!(req.preview(root).is_ok());
    Ok(())
}

#[test]
fn semantic_search_ranks_only_approved_reader_sources_and_sends_only_chosen_hits() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path();
    let book = linear_fixture(root)?;
    let scene = &book.scenes[2];
    let mut req = request(scene.path().to_str().unwrap(), &scene.read(root)?);
    req.options.query = "rescue at sea".into();
    req.options.semantic = true;
    let first = &book.scenes[0];
    let start = "Café. 🌊\n";
    let line = "The crew pulled a sailor from the waves.";
    write(root, &first.path(), &format!("{start}{line}"))?;
    let preview = req.preview(root)?;
    let review = preview.review.as_ref().unwrap();
    assert_eq!(review.passages().len(), 3);
    assert!(
        review
            .passages()
            .iter()
            .all(|s| !s.text.contains("FUTURE") && !s.text.contains("gate"))
    );
    assert!(!preview.prompt.contains(line));
    assert!(
        review
            .rank("broken".into(), |_, _| Ok(vec![f32::NAN]))
            .is_err()
    );
    let rank = review.rank("fixture".into(), |text, is_query| {
        Ok(if is_query || text.contains("sailor") {
            vec![1., 0.]
        } else {
            vec![1., 5.]
        })
    })?;
    let best = rank.candidates().next().unwrap();
    assert_eq!(best.text, line);
    let offset = start.chars().count();
    assert_eq!(
        best.sources[0].span,
        Some([offset, offset + line.chars().count()])
    );
    req.options.ranking = Some(rank.clone().into());
    assert!(!req.preview(root)?.prompt.contains(line));
    req.options.ranking = Some(rank.select([best.key()].into()).into());
    let shown = req.preview(root)?;
    assert!(shown.prompt.contains(line));
    assert!(!shown.prompt.contains("Café") && !shown.prompt.contains("bridge"));
    assert!(shown.estimated_input <= shown.input_limit);
    let hit = shown.sections.iter().position(|s| s.text == line).unwrap();
    let expanded = req.expand(root, &shown, &shown.expansion(hit, 0).unwrap())?;
    assert_eq!(expanded.sections.last().unwrap().text, start);
    assert!(!expanded.prompt.contains("bridge"));
    req.verify(root, &expanded)?;
    req.options.excluded.insert(best.key());
    assert!(req.verify(root, &expanded).is_err());
    assert!(!req.preview(root)?.prompt.contains(line));
    req.options.excluded.clear();
    req.options.audience = qt_novel::story_ledger::Audience::Character("Mara".into());
    assert!(req.preview(root).is_err());
    req.options.audience = qt_novel::story_ledger::Audience::Reader;
    write(root, &book.scenes[3].path(), "Another future revelation")?;
    req.verify(root, &shown)?;
    write(root, &book.scenes[1].path(), "Earlier source changed")?;
    assert!(req.verify(root, &shown).is_err());
    assert!(req.preview(root).is_err());
    Ok(())
}

#[test]
fn semantic_pages_bound_embedding_and_invalidate_old_review() -> Result<()> {
    use qt_novel::story_ledger::Audience;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let line = |i: usize| format!("🌊 Café passage {i:03}\r\n");
    let mut earlier = String::from("\r\n");
    for i in 0..300 {
        earlier.push_str(&line(i));
        if i == 0 || i == 127 || i == 255 {
            earlier.push_str(&line(i)); // repeated lines do not consume a slot
        }
        if i == 100 {
            earlier.push_str(&format!("{}\r\n", "é".repeat(513)));
        }
    }
    write(root, &book.scenes[1].path(), &earlier)?;
    write(root, &book.scenes[0].path(), &line(0))?;
    let current = &book.scenes[2];
    let mut req = request(current.path().to_str().unwrap(), &current.read(root)?);
    req.options.query = "unmatched query".into();
    req.options.semantic = true;
    let first = req.preview(root)?;
    let corpus = first.review.as_ref().unwrap();
    assert_eq!(corpus.passages().len(), 128);
    assert!(corpus.has_next_page());
    let mut embedded = Vec::new();
    let ranking = corpus.rank("fixture".into(), |text, query| {
        if !query {
            embedded.push(text.to_owned());
        }
        Ok(vec![1., 0.])
    })?;
    assert_eq!(embedded.len(), 128);
    assert_eq!(
        embedded,
        corpus
            .passages()
            .iter()
            .map(|s| s.text.clone())
            .collect::<Vec<_>>()
    );
    let selected = ranking.candidates().next().unwrap().clone();
    let source = &selected.sources[0];
    let [start, end] = source.span.unwrap();
    assert_eq!(
        earlier
            .chars()
            .skip(start)
            .take(end - start)
            .collect::<String>(),
        selected.text
    );
    req.options.ranking = Some(ranking.select([selected.key()].into()).into());
    let approved = req.preview(root)?;
    assert!(approved.prompt.contains(selected.text.trim_end()));
    assert!(!approved.prompt.contains(embedded[1].trim_end()));
    assert!(!approved.prompt.contains("FUTURE-REVEAL"));
    assert!(!approved.prompt.contains("unmatched query"));
    req.options.semantic_page = 1;
    assert!(
        req.preview(root).is_err(),
        "old ranking cannot authorize another page"
    );
    assert!(req.verify(root, &approved).is_err());
    req.options.ranking = None;
    let second = req.preview(root)?;
    let second_corpus = second.review.as_ref().unwrap();
    assert_eq!(second_corpus.passages().len(), 128);
    assert!(second_corpus.has_next_page());
    assert!(
        second_corpus
            .passages()
            .iter()
            .all(|s| !embedded.contains(&s.text))
    );
    let mut all: Vec<_> = corpus
        .passages()
        .iter()
        .chain(second_corpus.passages())
        .map(|s| s.text.clone())
        .collect();
    req.options.semantic_page = 2;
    let last = req.preview(root)?;
    let last_corpus = last.review.as_ref().unwrap();
    assert_eq!(last_corpus.passages().len(), 44);
    assert!(!last_corpus.has_next_page());
    all.extend(last_corpus.passages().iter().map(|s| s.text.clone()));
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 300);
    assert!(all.iter().all(|s| s.len() <= 1024 && s.contains("Café")));
    req.options.semantic_page = 0;
    assert_eq!(
        req.preview(root)?.review.as_ref().unwrap().passages(),
        corpus.passages()
    );
    req.options.semantic_page = 1;
    assert_eq!(
        req.preview(root)?.review.as_ref().unwrap().passages(),
        second_corpus.passages()
    );
    req.options.semantic_page = 32;
    assert!(req.preview(root).is_err(), "page outside bounded range");
    req.options.semantic_page = 0;
    req.options.audience = Audience::Character("Mara".into());
    assert!(req.preview(root).is_err());
    req.options.audience = Audience::Reader;
    req.options.semantic = false;
    req.options.ranking = Some(ranking.select([selected.key()].into()).into());
    assert!(req.preview(root).is_err());
    req.options.semantic = true;
    write(
        root,
        &book.scenes[1].path(),
        &format!("{earlier}A new passage.\n"),
    )?;
    assert!(req.verify(root, &approved).is_err());
    assert!(
        req.preview(root).is_err(),
        "source drift invalidates the ranking"
    );
    Ok(())
}

#[test]
fn semantic_scan_pins_skipped_scenes_and_stops_at_the_page_limit() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let old = book.scenes[0].path();
    let recent = book.scenes[1].path();
    let working = &book.scenes[2];
    let page: String = (0..128).map(|i| format!("Quay {i}\n")).collect();
    write(root, &recent, &page)?;
    write(root, &old, "One gull.\n")?;
    let mut req = request(working.path().to_str().unwrap(), &working.read(root)?);
    req.options = Options {
        query: "bird".into(),
        semantic: true,
        semantic_page: 1,
        ..Default::default()
    };
    let shown = req.preview(root)?;
    let corpus = shown.review.as_ref().unwrap();
    assert_eq!(corpus.passages().len(), 1);
    let rank = corpus.rank("fixture".into(), |text, query| {
        if !query {
            assert_eq!(text, "One gull.\n");
        }
        Ok(vec![1.])
    })?;
    // Even when page two is unchanged, a different first page breaks the review.
    write(root, &recent, &page.replace("Quay 0", "Pier 0"))?;
    assert!(req.verify(root, &shown).is_err());
    req.options.ranking = Some(rank.into());
    assert!(req.preview(root).is_err());
    req.options.ranking = None;
    req.options.semantic = false;
    assert!(req.preview(root).is_err());
    req.options.semantic = true;
    req.options.semantic_page = 31;
    let older: String = (0..4097).map(|i| format!("Station {i}\n")).collect();
    write(root, &old, &older)?;
    let last = req.preview(root)?.review.unwrap();
    assert_eq!(last.page(), 31);
    assert_eq!(last.passages().len(), 128);
    assert_eq!(last.passages().last().unwrap().text, "Station 3967\n");
    assert!(!last.has_next_page() && last.limit_reached());
    Ok(())
}

#[test]
fn passage_expansion_is_scoped_replayable_and_budgeted() -> Result<()> {
    use qt_novel::story_context::Evidence;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let prior = book.scenes[1].path();
    let hit = "À la mer 🌊 needle\n";
    let extra = "The tide swept over the stones.";
    write(root, &prior, &format!("{hit}{extra}"))?;
    let path = book.scenes[2].path();
    let mut req = request(path.to_str().unwrap(), "A draft.");
    req.span = Some([0, 8]);
    let base = req.preview(root)?;
    let i = base.sections.iter().position(|s| s.text == hit).unwrap();
    let link = base.expansion(i, 0).unwrap();
    assert_eq!(link.kind(), Evidence::Passage);
    let other = tempfile::tempdir()?;
    linear_fixture(other.path())?;
    write(other.path(), &prior, &format!("{hit}{extra}"))?;
    let twin = req.preview(other.path())?;
    assert_eq!(base.prompt, twin.prompt);
    assert!(req.expand(other.path(), &twin, &link).is_err());
    assert!(base.expansion(0, 0).is_none());
    assert!(base.expansion(i, 99).is_none());
    assert!(!base.prompt.contains(extra));
    let expanded = req.expand(root, &base, &link)?;
    assert_eq!(&expanded.sections[..base.sections.len()], &base.sections);
    let added = expanded.sections.last().unwrap();
    assert_eq!(added.text, extra);
    let n = hit.chars().count();
    assert_eq!(added.sources[0].span, Some([n, n + extra.chars().count()]));
    assert_eq!(
        expanded.estimated_input - base.estimated_input,
        expanded.prompt.len() - base.prompt.len()
    );
    assert!(!expanded.prompt.contains("FUTURE-REVEAL"));
    assert!(!expanded.prompt.contains("revision"));
    req.verify(root, &expanded)?;
    req.save_preview(root, &expanded, "fixture", "test")?;
    assert_eq!(req.reopen_preview(root, "fixture", "test")?, expanded);
    // Edit outside the visible excerpt, preserving the exact search hit.
    write(root, &prior, &format!("{hit}{extra} revised"))?;
    assert_eq!(req.preview(root)?.prompt, base.prompt);
    assert!(req.reopen_preview(root, "fixture", "test").is_err());
    write(root, &prior, &format!("{hit}{extra}"))?;
    assert!(req.expand(root, &expanded, &link).is_err());
    let mut forged = base.clone();
    forged.sections[i].sources[0].path = book.scenes[3].path();
    assert!(
        req.expand(root, &base, &forged.expansion(i, 0).unwrap())
            .is_err()
    );
    assert!(req.expand(root, &forged, &link).is_err());
    let mut changed = req.clone();
    changed.span = Some([1, 9]);
    assert!(changed.expand(root, &base, &link).is_err());
    changed = req.clone();
    changed.options.audience = qt_novel::story_ledger::Audience::Character("Mara".into());
    let restricted = changed.preview(root)?;
    assert!((0..restricted.sections.len()).all(|i| restricted.expansion(i, 0).is_none()));
    assert!(changed.expand(root, &restricted, &link).is_err());
    changed = req.clone();
    changed.context_window = expanded.estimated_input + req.output_reserve - 1;
    let tight = changed.preview(root)?;
    assert_eq!(tight.prompt, base.prompt);
    assert!(
        changed
            .expand(root, &tight, &tight.expansion(i, 0).unwrap())
            .unwrap_err()
            .to_string()
            .contains("budget")
    );
    assert!(changed.verify(root, &base).is_err());
    write(root, &prior, &format!("{hit}A different ending."))?;
    assert!(req.verify(root, &expanded).is_err());
    assert!(req.expand(root, &base, &link).is_err());
    Ok(())
}

#[test]
fn editorial_tasks_scope_support_and_reject_forged_or_stale_replies() -> Result<()> {
    use qt_novel::story_ledger::Audience;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let path = book.scenes[2].path();
    let prose = fs::read_to_string(root.join(&path))?;
    for task in [Task::Style, Task::Pacing] {
        let mut req = request(path.to_str().unwrap(), &prose);
        req.options.task = task;
        req.options.facts = false;
        req.options.examples = task == Task::Style;
        req.options.summaries = task == Task::Pacing;
        let preview = req.preview(root)?;
        assert!(!joined(&preview).contains("READER-NEEDLE-FACT"));
        assert!(!joined(&preview).contains("FUTURE-REVEAL"));
        let support = preview
            .sections
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, s)| !s.text.is_empty() && s.text != prose);
        let mut reply = json!({"findings":[{"quote":"At dawn","advice":"Preserve the pause."}]});
        if let Some((i, section)) = support {
            let quote: String = section.text.chars().take(20).collect();
            reply["findings"][0]["support"] = json!({"section":i + 1,"quote":quote});
        }
        assert!(req.accept(root, &preview, &reply.to_string()).is_ok());
        let mut forged = reply.clone();
        forged["findings"][0]["quote"] = json!("The public road never appeared.");
        assert!(req.accept(root, &preview, &forged.to_string()).is_err());
        forged = reply.clone();
        forged["findings"][0]["support"] = json!({"section":999,"quote":"invented"});
        assert!(req.accept(root, &preview, &forged.to_string()).is_err());
        if let Some((i, _)) = support {
            forged["findings"][0]["support"] = json!({"section":i + 1,"quote":"invented"});
            assert!(req.accept(root, &preview, &forged.to_string()).is_err());
        }
        let link = (0..preview.sections.len()).find_map(|i| preview.expansion(i, 0));
        let link = link.expect("Earlier passage should be expandable");
        let mut changed = req.clone();
        changed.options.task = Task::LineEdit;
        assert!(changed.expand(root, &preview, &link).is_err());
        assert!(changed.accept(root, &preview, &reply.to_string()).is_err());
        changed = req.clone();
        changed.options.facts = true;
        assert!(changed.preview(root).is_err());
        changed = req.clone();
        match task {
            Task::Pacing => {
                changed.options.style = true;
                assert!(changed.preview(root).is_err());
                changed.options.style = false;
                changed.options.examples = true;
            }
            Task::Style => changed.options.summaries = true,
            _ => unreachable!(),
        }
        assert!(changed.preview(root).is_err());
        changed = req.clone();
        changed.options.audience = Audience::Character("Mara".into());
        assert!(changed.preview(root).is_err());
        assert!(changed.accept(root, &preview, &reply.to_string()).is_err());
        assert!(changed.expand(root, &preview, &link).is_err());
        fs::write(root.join(&path), "Changed working passage")?;
        assert!(req.accept(root, &preview, &reply.to_string()).is_err());
        fs::write(root.join(&path), &prose)?;
    }
    Ok(())
}

#[test]
fn editorial_plain_markdown_needs_no_novel_metadata() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let prose = "The quiet harbor waited.";
    fs::write(root.join("draft.md"), prose)?;
    fs::write(root.join("style.md"), "PRIVATE AUTHOR RULE")?;
    for task in [Task::Style, Task::Pacing] {
        let mut req = request("draft.md", prose);
        req.options.task = task;
        req.options.facts = false;
        req.options.examples = false;
        req.options.summaries = false;
        let preview = req.preview(root)?;
        assert_eq!(preview.sections.len(), 1);
        assert!(!preview.prompt.contains("PRIVATE AUTHOR RULE"));
        assert!(
            req.accept(
                root,
                &preview,
                r#"{"findings":[{"quote":"quiet harbor","advice":"Keep the rhythm."}]}"#
            )
            .is_ok()
        );
        assert!(!root.join("novel.json").exists());
        assert!(!root.join(".qt").exists());
    }
    Ok(())
}

#[test]
fn typed_editorial_feedback_tracks_unique_scalar_spans() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let text = "前é: banana café!";
    fs::write(root.join("draft.md"), text)?;
    let mut req = request("draft.md", "banana café!");
    req.span = Some([4, 16]);
    req.options.task = Task::Style;
    req.options.facts = false;
    req.options.examples = false;
    req.options.summaries = false;
    let preview = req.preview(root)?;
    let reply =
        r#"{"findings":[{"quote":"ana","advice":"Repeated."},{"quote":"café","advice":"Keep."}]}"#;
    let (report, notes) = req.accept_feedback(root, &preview, reply)?;
    assert_eq!(report, req.accept(root, &preview, reply)?);
    assert_eq!(notes[0].span, None); // overlapping occurrences
    assert_eq!(notes[1].span, Some([11, 15]));
    assert_eq!(notes[1].advice, "Keep.");
    assert!(
        req.accept_feedback(
            root,
            &preview,
            r#"{"findings":[{"quote":"missing","advice":"No."}]}"#
        )
        .is_err()
    );
    let mut other = req.clone();
    other.options.task = Task::LineEdit;
    let other_preview = other.preview(root)?;
    let (raw, notes) = other.accept_feedback(root, &other_preview, "Proposed prose")?;
    assert_eq!(raw, "Proposed prose");
    assert!(notes.is_empty());
    fs::write(root.join("draft.md"), "changed")?;
    assert!(req.accept_feedback(root, &preview, reply).is_err());
    Ok(())
}

#[test]
fn saved_task_rebuilds_only_for_the_same_local_scope_and_never_stores_prose() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("private-draft.md"), "First version.")?;
    let req = request("private-draft.md", "Private current working draft.");
    let preview = req.preview(root)?;
    assert!(req.reopen_preview(root, "local", "fixture").is_err());
    assert!(!root.join(".qt").exists());
    req.save_preview(root, &preview, "local", "fixture")?;
    assert!(!root.join("novel.json").exists());
    let path = fs::read_dir(root.join(".qt/novelist/task-previews"))?
        .next()
        .unwrap()?
        .path();
    let raw = fs::read_to_string(&path)?;
    for hidden in [
        "First version",
        "Private",
        "private-draft",
        "fixture",
        "needle",
        "Working passage",
    ] {
        assert!(!raw.contains(hidden));
    }
    assert_eq!(req.reopen_preview(root, "local", "fixture")?, preview);
    assert!(req.reopen_preview(root, "remote", "fixture").is_err());
    assert!(req.reopen_preview(root, "local", "another").is_err());
    for i in 0..5 {
        let mut other = req.clone();
        match i {
            0 => other.options.task = Task::LineEdit,
            1 => other.output_reserve += 1,
            2 => other.span = Some([0, 5]),
            3 => other.prose.push('!'),
            _ => other.options.query.clear(),
        }
        assert!(other.reopen_preview(root, "local", "fixture").is_err());
    }
    fs::write(root.join("style.md"), "New instructions.")?;
    assert!(req.reopen_preview(root, "local", "fixture").is_err());
    assert!(
        req.save_preview(root, &preview, "local", "fixture")
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, raw);
    fs::remove_file(root.join("style.md"))?;
    let mut corrupt: serde_json::Value = serde_json::from_str(&raw)?;
    corrupt["steps"] = json!([{"Planning":0}]);
    fs::write(&path, serde_json::to_vec(&corrupt)?)?;
    assert!(req.reopen_preview(root, "local", "fixture").is_err());
    Ok(())
}

#[test]
fn saved_input_report_separates_tasks_and_keeps_legacy_and_corrupt_slots_isolated() -> Result<()> {
    use qt_novel::story_context::{PreviewAccess, preview_report};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let files: Vec<_> = book.scenes.iter().map(|s| s.path()).collect();
    let scan = || preview_report(root, &files, PreviewAccess::default());
    assert!(scan()?.tasks.is_empty());
    let save = |i: usize| -> Result<_> {
        let mut req = request(files[i].to_str().unwrap(), &book.scenes[i].read(root)?);
        req.options.facts = false;
        req.options.examples = false;
        req.options.summaries = false;
        req.options.query = "quiet".into();
        req.save_preview(root, &req.preview(root)?, "provider", "model")?;
        Ok(req)
    };
    let first = save(0)?;
    let later = save(2)?;
    let report = scan()?;
    assert_eq!(report.tasks.len(), 2);
    assert!(
        report
            .tasks
            .iter()
            .all(|t| t.changed.is_empty() && t.unavailable == 0)
    );
    let old = book.scenes[1].read(root)?;
    write(root, &files[1], "A quiet new match.")?;
    let report = scan()?;
    assert_eq!(report.tasks[0].document.as_ref(), Some(&files[2]));
    assert_eq!(report.tasks[0].changed, files[1..2]);
    assert!(report.tasks[1].changed.is_empty());
    assert!(later.reopen_preview(root, "provider", "model").is_err());
    first.reopen_preview(root, "provider", "model")?;
    write(root, &files[1], &old)?;
    assert!(scan()?.tasks.iter().all(|t| t.changed.is_empty()));
    let limited = preview_report(root, &files[..1], PreviewAccess::default())?;
    assert!(
        limited
            .tasks
            .iter()
            .any(|t| t.unavailable > 0 && t.document.is_none())
    );
    let rules = fs::read(root.join("style.md"))?;
    fs::write(root.join("style.md"), "Private instructions")?;
    assert!(
        scan()?
            .tasks
            .iter()
            .all(|t| t.changed == [std::path::PathBuf::from("style.md")])
    );
    fs::write(root.join("style.md"), rules)?;
    let dir = root.join(".qt/novelist/task-previews");
    let path = fs::read_dir(&dir)?.next().unwrap()?.path();
    let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    legacy.as_object_mut().unwrap().remove("inputs");
    legacy["schema"] = json!(1);
    fs::write(path, serde_json::to_vec(&legacy)?)?;
    fs::write(dir.join(format!("{}.json", "a".repeat(64))), "broken")?;
    let report = scan()?;
    assert_eq!(
        (report.tasks.len(), report.legacy, report.invalid),
        (1, 1, 1)
    );
    first.reopen_preview(root, "provider", "model")?;
    later.reopen_preview(root, "provider", "model")?;
    Ok(())
}

#[test]
fn reconnect_exact_example_preserves_source_and_disclosure_across_history() -> Result<()> {
    use qt_novel::memory_library as lib;
    for linked in [true, false] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut book = if linked {
            fs::write(root.join("opening.md"), "Old example")?;
            Book::start_project(
                root,
                Some(("opening.md".into(), "Start".into(), "One".into())),
            )?
        } else {
            Book::create(root, "Start")?
        };
        book.add_scene(root, "Reveal")?;
        let path = book.scenes[0].path();
        write(root, &path, "Old example")?;
        let entry = Entry {
            kind: Kind::Example,
            label: "Voice".into(),
            text: "Old example".into(),
            decisions: vec![],
            reveal: book.scenes[1].id.clone(),
            sources: vec![Anchor {
                scene: book.scenes[0].id.clone(),
                span: Some([0, 11]),
                digest: digest("Old example"),
            }],
        };
        let first = save_library(
            root,
            &Library::default(),
            Library {
                entries: vec![entry.clone()],
                ..Default::default()
            },
        )?;
        let text = "🌊 New example.";
        write(root, &path, text)?;
        assert_eq!(lib::source_issues(root, &book, &first)?, [0]);
        let mut next = entry.clone();
        next.sources[0].digest = digest(text);
        next.sources[0].span = Some([2, 13]);
        assert!(lib::revise(root, &book, &first, 0, next.clone()).is_err());
        next.text = "New example".into();
        next.reveal.clear();
        assert!(lib::revise(root, &book, &first, 0, next.clone()).is_err());
        next.reveal = entry.reveal.clone();
        write(root, &path, "Edited after review")?;
        assert!(lib::revise(root, &book, &first, 0, next.clone()).is_err());
        assert_eq!(lib::load(root)?, first);
        write(root, &path, text)?;
        let renewed = lib::revise(root, &book, &first, 0, next.clone())?;
        assert!(lib::revise(root, &book, &first, 0, next.clone()).is_err());
        assert_eq!(renewed.history[0].entry, entry);
        assert_eq!(renewed.history[0].replaced_at, 2);
        assert!(lib::eligible(&renewed, root, &book, 0)?.is_empty());
        assert_eq!(lib::eligible(&renewed, root, &book, 1)?, [&next]);
        let mut tampered = renewed.clone();
        tampered.history.clear();
        assert!(save_library(root, &renewed, tampered).is_err());
        let snap = book.create_snapshot(root, "reconnected")?;
        write(root, &path, "Old example")?;
        assert!(
            lib::eligible(&renewed, root, &book, 1)?.is_empty(),
            "archived version cannot revive"
        );
        Book::restore_snapshot(root, &snap.id)?;
        assert_eq!(lib::load(root)?, renewed);
    }
    Ok(())
}

#[test]
fn extraction_is_reader_only_unique_and_revision_bound() -> Result<()> {
    use qt_novel::story_context::ProposalKind;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("draft.md"), "前é: banana café!")?;
    fs::write(root.join("style.md"), "private rules")?;
    let mut req = request("draft.md", "banana café!");
    req.span = Some([4, 16]);
    req.options.task = Task::Extract;
    req.options.query.clear();
    req.options.facts = false;
    req.options.style = false;
    req.options.examples = false;
    req.options.summaries = false;
    let preview = req.preview(root)?;
    assert_eq!(preview.sections.len(), 1);
    let reply = r#"{"findings":[{"kind":"speaker","quote":"café","proposal":"Ada"}]}"#;
    let (_, notes) = req.accept_feedback(root, &preview, reply)?;
    assert_eq!(notes[0].kind, Some(ProposalKind::Speaker));
    assert_eq!(notes[0].span, Some([11, 15]));
    for bad in [
        r#"{"findings":[{"kind":"event","quote":"ana","proposal":"x"}]}"#,
        r#"{"findings":[{"kind":"event","quote":"café","proposal":"x","support":null}]}"#,
        r#"{"findings":[{"kind":"event","quote":"café","proposal":"x"},{"kind":"speaker","quote":"café","proposal":"y"}]}"#,
    ] {
        assert!(req.accept_feedback(root, &preview, bad).is_err());
    }
    let mut other = req.clone();
    other.options.audience = qt_novel::story_ledger::Audience::Author;
    assert!(other.preview(root).is_err());
    fs::write(root.join("draft.md"), "changed")?;
    assert!(req.accept_feedback(root, &preview, reply).is_err());
    Ok(())
}

#[test]
fn revised_summary_does_not_reauthorize_stale_or_later_summaries() -> Result<()> {
    use qt_novel::memory_library::{load, revise};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let book = linear_fixture(root)?;
    let scene = &book.scenes[2];
    let req = request(scene.path().to_str().unwrap(), &scene.read(root)?);
    let original = load(root)?;
    let mut draft = original.clone();
    let start = draft.entries.len();
    for kind in [Kind::Scene, Kind::Chapter, Kind::Act, Kind::Novel] {
        let count = if kind == Kind::Scene { 1 } else { 2 };
        let mut sources = vec![];
        for source in &book.scenes[..count] {
            sources.push(Anchor {
                scene: source.id.clone(),
                digest: digest(&source.read(root)?),
                span: None,
            });
        }
        draft.entries.push(Entry {
            kind,
            sources,
            decisions: vec![],
            label: format!("Early {kind:?}"),
            text: format!("Approved {kind:?} account"),
            reveal: book.scenes[count - 1].id.clone(),
        });
    }
    let mut embargo = draft.entries.last().unwrap().clone();
    embargo.reveal = book.scenes[3].id.clone();
    embargo.label = "Later disclosure".into();
    embargo.text = "UNREVEALED-NOVEL".into();
    draft.entries.push(embargo);
    let library = save_library(root, &original, draft)?;
    let preview = req.preview(root)?;
    for entry in &library.entries[start..start + 4] {
        let section = preview
            .sections
            .iter()
            .find(|s| s.text == entry.text)
            .unwrap();
        assert_eq!(section.sources.len(), entry.sources.len());
        for (source, expected) in section.sources.iter().zip(&entry.sources) {
            assert_eq!(source.revision, expected.digest);
            assert_eq!(
                digest(&fs::read_to_string(root.join(&source.path))?),
                expected.digest
            );
        }
    }
    assert!(!preview.prompt.contains("UNREVEALED"));
    let changed = "Mara revises her account of the crossing.";
    write(root, &book.scenes[1].path(), changed)?;
    assert!(req.verify(root, &preview).is_err());
    let filtered = req.preview(root)?;
    assert!(filtered.prompt.contains("Approved Scene account"));
    assert!(!filtered.prompt.contains("Approved Chapter account"));
    let mut chapter = library.entries[start + 1].clone();
    chapter.sources[1].digest = digest(changed);
    chapter.text = "Revised crossing account".into();
    let next = revise(root, &book, &library, start + 1, chapter)?;
    assert_eq!(next.history[0].entry, library.entries[start + 1]);
    let refreshed = req.preview(root)?;
    assert_eq!(refreshed.library_revision, Some(next.revision));
    assert!(refreshed.prompt.contains("Revised crossing account"));
    for hidden in [
        "Approved Chapter",
        "Approved Act",
        "Approved Novel",
        "UNREVEALED",
        "FUTURE-REVEAL",
    ] {
        assert!(!refreshed.prompt.contains(hidden));
    }
    Ok(())
}

#[test]
fn linear_summary_ranking_is_disclosed_bounded_and_local() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut book = Book::create(root, "Summary ranking")?;
    for title in ["Second", "Third", "Current", "Future"] {
        book.add_scene(root, title)?;
    }
    for (i, scene) in book.scenes.iter().enumerate() {
        write(root, &scene.path(), &format!("Scene {i} has plain prose."))?;
    }
    let entry = |scene: usize, label: &str, text: &str| -> Result<Entry> {
        let source = &book.scenes[scene];
        Ok(Entry {
            decisions: vec![],
            kind: Kind::Scene,
            label: label.into(),
            text: text.into(),
            sources: vec![Anchor {
                scene: source.id.clone(),
                digest: digest(&source.read(root)?),
                span: None,
            }],
            reveal: source.id.clone(),
        })
    };
    let padding = "x".repeat(180);
    let generic = format!("Generic account {padding}");
    let label = format!("Label account {padding}");
    let older = format!("needle older account {padding}");
    let newer = format!("needle newer account {padding}");
    let future = format!("needle FUTURE account {padding}");
    save_library(
        root,
        &Library::default(),
        Library {
            entries: vec![
                entry(2, "Generic", &generic)?,
                entry(1, "Needle topic", &label)?,
                entry(0, "Older", &older)?,
                entry(2, "Newer", &newer)?,
                entry(4, "Needle future", &future)?,
            ],
            ..Default::default()
        },
    )?;
    let current = &book.scenes[3];
    let mut req = request(current.path().to_str().unwrap(), &current.read(root)?);
    req.options.examples = false;
    req.options.facts = false;
    let full = req.preview(root)?;
    let ranked: Vec<_> = full
        .sections
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind.starts_with("Scene ·"))
        .collect();
    assert_eq!(
        ranked
            .iter()
            .map(|(_, s)| s.text.as_str())
            .collect::<Vec<_>>(),
        [
            newer.as_str(),
            older.as_str(),
            label.as_str(),
            generic.as_str()
        ]
    );
    let reasons: Vec<_> = ranked
        .iter()
        .map(|(index, _)| full.selection_reason(*index).unwrap())
        .collect();
    assert_eq!(reasons[0], reasons[1]);
    assert_ne!(reasons[0], reasons[2]);
    assert_ne!(reasons[2], reasons[3]);
    assert!(full.selection_reason(full.sections.len()).is_none());
    for (_, section) in &ranked {
        let source = &section.sources[0];
        assert_eq!(
            source.revision,
            digest(&fs::read_to_string(root.join(&source.path))?)
        );
    }
    let provider: serde_json::Value = serde_json::from_str(&full.prompt)?;
    for section in provider["sections"].as_array().unwrap() {
        let fields = section.as_object().unwrap();
        assert_eq!(fields.len(), 2);
        assert!(fields.contains_key("kind") && fields.contains_key("text"));
    }
    for reason in reasons {
        assert!(!full.prompt.contains(reason));
    }

    // Leave room for one padded summary, but not two.
    let mut base = req.clone();
    base.options.summaries = false;
    let baseline = base.preview(root)?;
    req.context_window = req.output_reserve + baseline.estimated_input + 330;
    let tight = req.preview(root)?;
    assert!(tight.estimated_input <= tight.input_limit);
    assert!(tight.omitted > 0);
    assert!(tight.sections.iter().any(|s| s.text == newer));
    assert!(
        !tight
            .sections
            .iter()
            .any(|s| s.text == older || s.text == label || s.text == generic)
    );
    assert!(!tight.prompt.contains("FUTURE"));
    write(
        root,
        &book.scenes[4].path(),
        "needle needle needle FUTURE changed",
    )?;
    let after = req.preview(root)?;
    assert_eq!(tight.prompt, after.prompt);
    assert_eq!(tight.sections, after.sections);
    for i in 0..tight.sections.len() {
        assert_eq!(tight.selection_reason(i), after.selection_reason(i));
    }
    Ok(())
}

#[test]
fn task_change_requires_fresh_review_and_prioritizes_its_own_sources() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let book = linear_fixture(root)?;
    let scene = &book.scenes[0];
    let source = scene.read(root)?;
    let example = "Mara finds the needle";
    let current = qt_novel::memory_library::load(root)?;
    let mut library = current.clone();
    for (kind, text, span) in [
        (Kind::Scene, "The needle is found", None),
        (Kind::Example, example, Some([0, example.chars().count()])),
    ] {
        library.entries.push(Entry {
            decisions: vec![],
            kind,
            label: "Wall".into(),
            text: text.into(),
            sources: vec![Anchor {
                scene: scene.id.clone(),
                digest: digest(&source),
                span,
            }],
            reveal: scene.id.clone(),
        });
    }
    save_library(root, &current, library)?;
    let here = &book.scenes[2];
    let mut req = request(here.path().to_str().unwrap(), &here.read(root)?);
    let earlier = req.preview(root)?;
    assert_eq!(earlier.sections[earlier.required].kind, "Disclosed fact");
    for (task, expected) in [
        (Task::LineEdit, example),
        (Task::Style, example),
        (Task::Pacing, "The needle is found"),
    ] {
        req.options.task = task;
        req.options.facts = !task.is_editorial();
        req.options.examples = task != Task::Pacing;
        req.options.summaries = task != Task::Style;
        let preview = req.preview(root)?;
        assert_eq!(preview.sections[preview.required].text, expected);
        assert!(!preview.prompt.contains("FUTURE"));
        assert!(req.verify(root, &earlier).is_err());
    }
    Ok(())
}
