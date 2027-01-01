use anyhow::Result;
use qt_novel::{
    TwineArchive, TwineDraft, TwineFormat, TwineRecovery, TwineResolution, TwineSource,
};
use std::{collections::BTreeMap, fs, sync::Arc};

const PIER: &str = include_str!("fixtures/harlowe-roundtrip.twee");
fn body<'a>(source: &'a TwineSource, name: &str) -> &'a str {
    &source
        .passages()
        .iter()
        .find(|p| p.name == name)
        .unwrap()
        .body
}
fn edit(source: &TwineSource) -> BTreeMap<String, String> {
    BTreeMap::from([(
        "Signal Gate".into(),
        body(source, "Signal Gate")
            .replace("_threshold to 2", "_threshold to 3")
            .replace(
                "The lantern glows by the café.",
                "The lantern shines above the café.",
            ),
    )])
}

#[test]
fn exact_dispatch_and_creation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("draft.twee");
    let first = TwineSource::create_harlowe(&path, "Le café")?;
    assert_eq!(first.format(), TwineFormat::Harlowe339);
    assert_eq!(first.title(), "Le café");
    assert!(TwineSource::create_harlowe(&path, "Again").is_err());
    let next = TwineSource::create_harlowe(&dir.path().join("new.twee"), "Le café")?;
    assert_ne!(first.metadata()["ifid"], next.metadata()["ifid"]);
    assert_eq!(first.metadata()["ifid"].as_str().unwrap().len(), 36);
    assert!(first.sugarcube().is_err());
    assert!(
        first
            .sugarcube_player_html(&path, &BTreeMap::new(), None)
            .is_err()
    );
    for changed in [
        PIER.replace("Harlowe", "harlowe"),
        PIER.replace("3.3.9", "3.3.8"),
        PIER.replace("Harlowe", "SugarCube"),
    ] {
        let other = TwineSource::parse(&changed)?;
        assert_eq!(other.format(), TwineFormat::Other);
        assert!(other.edited_twee(&edit(&other)).is_err());
    }
    Ok(())
}

#[test]
fn native_draft_recovery_and_reviewed_reimport() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("story.twee");
    fs::write(&file, PIER)?;
    let source = TwineSource::open(&file)?;
    let index = source
        .passages()
        .iter()
        .position(|p| p.name == "Signal Gate")
        .unwrap();
    let id = source.passages()[index].id.clone();
    let draft = TwineDraft {
        edits: edit(&source),
        source: Arc::new(source),
        path: file.clone(),
        selected: index,
        exported: None,
    };
    let store = root.join("private");
    fs::create_dir(&store)?;
    let recovery = TwineRecovery::open(&store, root, "test-project")?;
    recovery.save(&draft)?;
    drop(recovery);
    let restored = TwineRecovery::open(&store, root, "test-project")?
        .load()?
        .unwrap();
    assert_eq!(restored.source.passages()[restored.selected].id, id);
    let output = root.join("edited.twee");
    restored
        .source
        .export_edited(&file, &output, &restored.edits)?;
    assert_eq!(fs::read_to_string(&file)?, PIER);
    assert_eq!(
        fs::read_to_string(&output)?,
        PIER.replace("to 2)", "to 3)")
            .replace("glows by", "shines above")
    );
    fs::write(&file, PIER.replace("glows by", "burns beside"))?;
    let plan = restored
        .source
        .reimport(TwineSource::open(&file)?, &restored.edits)?;
    assert_eq!(plan.conflicts(), ["Signal Gate"]);
    assert!(plan.resolve(&file, &BTreeMap::new()).is_err());
    let decisions = BTreeMap::from([("Signal Gate".into(), TwineResolution::Local)]);
    assert_eq!(plan.resolve(&file, &decisions)?, restored.edits);
    fs::write(&file, PIER)?;
    assert!(plan.resolve(&file, &decisions).is_err());
    let (a, b) = PIER.split_once(":: Quay").unwrap();
    let part = root.join("rest.tw");
    fs::write(&file, a)?;
    fs::write(&part, format!(":: Quay{b}"))?;
    let multi = TwineSource::open_parts(&[file, part.clone()])?;
    assert_eq!(
        multi.edited_twee(&edit(&multi))?.source_file("Signal Gate"),
        Some(part.as_path())
    );
    Ok(())
}

#[test]
fn inert_assets_and_archive_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("archive.html");
    let html = r#"<tw-storydata name="Pier" format="Harlowe" format-version="3.3.9" ifid="ABC" startnode="1"><style role="stylesheet">body {color:red}</style><script role="script">window.pier = 1;</script><tw-passagedata pid="1" name="Start" tags="test">(print: &quot;é&quot;)</tw-passagedata></tw-storydata>"#;
    fs::write(
        &path,
        format!(
            "<script>outerPlayer()</script>{html}{}",
            html.replace("ABC", "DEF").replace("Pier", "Other")
        ),
    )?;
    let story = TwineArchive::open(&path)?.select(&path, "ABC")?;
    let twee = story.edited_twee(&BTreeMap::new())?;
    assert!(twee.original().contains("[script]"));
    assert!(twee.original().contains("window.pier = 1;"));
    assert!(twee.original().contains("body {color:red}"));
    assert!(!twee.original().contains("outerPlayer") && !twee.original().contains("Other"));
    assert_eq!(body(&twee, "Start"), "(print: \"é\")");
    Ok(())
}

#[test]
fn native_harlowe_css_and_passage_assets_require_review_and_embed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let path = root.join("story.twee");
    let css = r#":: Observatory Styles [stylesheet]
tw-sidebar { opacity: 0.8; }
tw-story { font-family: serif; background-image: url("art/sky.png"); }
"#;
    let story = PIER.replace(
        "The harbour is quiet.",
        r#"The harbour is quiet.
<img alt="Calibration mark" src="art/sky.png">
<audio controls src="art/bell.wav"></audio>"#,
    ) + "\n"
        + css;
    fs::create_dir(root.join("art"))?;
    let wave=b"RIFF&\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x02\0\0\0\x80\x80";
    fs::write(root.join("art/bell.wav"), wave)?;
    let image = image::RgbImage::from_pixel(4, 4, image::Rgb([40, 80, 120]));
    image.save(root.join("art/sky.png"))?;
    fs::write(&path, story.as_bytes())?;
    let original = fs::read(&path)?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = source.review_harlowe(&path, &edits)?;
    assert_eq!(
        review.files().collect::<Vec<_>>(),
        ["art/bell.wav", "art/sky.png"]
    );
    let output = root.join("published.html");
    source.export_harlowe_html(&path, &output, &edits, &review)?;
    let html = fs::read_to_string(&output)?;
    assert!(html.contains("tw-sidebar { opacity: 0.8; }"));
    assert!(html.contains("font-family: serif"));
    let returned = TwineSource::open(&output)?;
    assert!(body(&returned, "Quay").contains("data:audio/wav;base64,"));
    assert!(body(&returned, "Quay").contains("data:image/png;base64,"));
    assert!(html.matches("data:image/png;base64,").count() >= 2);
    assert_eq!(fs::read(&path)?, original);

    review.check_playback_files(&source, &path)?;
    image::RgbImage::from_pixel(4, 4, image::Rgb([100, 20, 30])).save(root.join("art/sky.png"))?;
    assert!(review.check_playback_files(&source, &path).is_err());
    assert!(
        source
            .export_harlowe_html(&path, &root.join("stale.html"), &edits, &review)
            .is_err()
    );
    let fresh = source.review_harlowe(&path, &edits)?;
    source.export_harlowe_html(&path, &root.join("fresh.html"), &edits, &fresh)?;
    assert!(
        fs::read_to_string(root.join("fresh.html"))?
            .matches("data:image/png;base64,")
            .count()
            >= 2
    );
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
#[ignore = "use stock Twine 2.12.1 output from sdk/check-harlowe.cjs"]
fn stock_bracken_pier() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var_os("QT_HARLOWE_STOCK").unwrap());
    let original = TwineSource::parse(PIER)?;
    for file in ["published.html", "returned.twee"] {
        let source = TwineSource::open(&dir.join(file))?;
        assert_eq!(source.format(), TwineFormat::Harlowe339);
        let edited = source.edited_twee(&edit(&source))?;
        for key in ["ifid", "start", "format", "format-version", "tag-colors"] {
            assert_eq!(original.metadata()[key], edited.metadata()[key], "{key}");
        }
        for p in original.passages() {
            let q = edited.passages().iter().find(|q| q.id == p.id).unwrap();
            assert_eq!(p.tags, q.tags);
            assert_eq!(p.metadata["position"], q.metadata["position"]);
            assert_eq!(
                q.body,
                edit(&original).get(&p.name).unwrap_or(&p.body).as_str()
            );
        }
    }
    Ok(())
}

#[test]
fn passage_map_keeps_computed_and_verbatim_references_source_backed() -> Result<()> {
    use qt_novel::PassageEdit;
    let raw = format!(
        "{PIER}\n:: Extra\nÉté 🌊 [[Open]] (go-to: $next) (set: $label to \"[[Open]]\") `[[Open]]`\n\n:: Custom [script]\nlet text = '[[Open]]';\n"
    );
    let story = TwineSource::parse(&raw)?;
    let refs = story.harlowe_references()?;
    let target = refs
        .iter()
        .find(|r| r.passage == "Signal Gate" && r.target.as_deref() == Some("Open"))
        .unwrap();
    assert!(target.conditional);
    assert_eq!(&body(&story, "Signal Gate")[target.span.clone()], "Open");
    assert!(refs.iter().any(
        |r| r.target.is_none() && &body(&story, &r.passage)[r.span.clone()] == "(go-to: $next)"
    ));
    let id = story
        .passages()
        .iter()
        .find(|p| p.name == "Open")
        .unwrap()
        .id
        .clone();
    let (renamed, edits) = story.arrange(
        &edit(&story),
        PassageEdit::Rename {
            from: "Open".into(),
            to: "Return".into(),
        },
    )?;
    assert_eq!(
        renamed
            .passages()
            .iter()
            .find(|p| p.name == "Return")
            .unwrap()
            .id,
        id
    );
    let edited = renamed.edited_twee(&edits)?;
    assert!(body(&edited, "Signal Gate").contains("(link-goto: \"Unlock\", \"Return\")"));
    assert!(body(&edited, "Signal Gate").contains("_threshold to 3"));
    assert_eq!(
        body(&edited, "Extra"),
        "Été 🌊 [[Open->Return]] (go-to: $next) (set: $label to \"[[Open]]\") `[[Open]]`"
    );
    assert_eq!(body(&edited, "Custom"), body(&story, "Custom"));
    Ok(())
}

#[test]
fn connect_only_adds_links_the_map_can_follow() -> Result<()> {
    use qt_novel::PassageEdit;
    let story = TwineSource::parse(&format!(
        "{PIER}\n:: Why?\nAnswer\n\n:: Captain's Room\nLook\n"
    ))?;
    let connect = |to: &str| {
        story.arrange(
            &BTreeMap::new(),
            PassageEdit::Connect {
                from: "Quay".into(),
                to: to.into(),
                label: "Ask".into(),
            },
        )
    };
    let (source, edits) = connect("Why?")?;
    assert!(
        source
            .edited_twee(&edits)?
            .harlowe_references()?
            .iter()
            .any(|r| r.target.as_deref() == Some("Why?"))
    );
    assert!(connect("Captain's Room").is_err());
    Ok(())
}

#[test]
fn quoted_closes_and_nested_or_unclosed_targets_never_rewrite_fake_links() -> Result<()> {
    use qt_novel::PassageEdit;
    for (args, closed) in [
        (r#"(go-to: "A) [[Old]]")"#, true),
        (r#"(go-to: 'A) [[Old]]')"#, true),
        (r#"(go-to: "A\") [[Old]]")"#, true),
        (r#"(link-goto: "A) [[Old]]", (str: "B) [[Old]]"))"#, true),
        (r#"(display: (either: (str: "[[Old]]"), "Old"))"#, true),
        (r#"(go-to: "unterminated) [[Old]]"#, false),
        (r#"(go-to: (str: "Old") [[Old]]"#, false),
    ] {
        let text = format!("{PIER}\n:: Old\nTarget\n\n:: Example\n{args}\n[[Old]]\n");
        let source = TwineSource::parse(&text)?;
        let (changed, _) = source.arrange(
            &BTreeMap::new(),
            PassageEdit::Rename {
                from: "Old".into(),
                to: "New".into(),
            },
        )?;
        let last = if closed { "[[Old->New]]" } else { "[[Old]]" };
        assert_eq!(body(&changed, "Example"), format!("{args}\n{last}"));
        let refs = source.harlowe_references()?;
        let uncertain = refs
            .iter()
            .find(|r| r.passage == "Example" && r.target.is_none())
            .unwrap();
        assert!(body(&source, "Example")[uncertain.span.clone()].starts_with(args));
    }
    Ok(())
}

#[test]
fn scanning_recovers_after_complete_opaque_regions() -> Result<()> {
    use qt_novel::PassageEdit;
    let text = r#"<img alt="> [[Old]]"> <!-- [[Old]] --> `[[Old]]` <script>let x='[[Old]]'</script> 2 < 3"#;
    let story = TwineSource::parse(&format!("{PIER}\n:: Old\nX\n\n:: Proof\n{text} [[Old]]"))?;
    let (new, _) = story.arrange(
        &BTreeMap::new(),
        PassageEdit::Rename {
            from: "Old".into(),
            to: "New".into(),
        },
    )?;
    assert_eq!(body(&new, "Proof"), format!("{text} [[Old->New]]"));
    Ok(())
}

#[test]
fn reviewed_publication_is_revision_bound_and_reopens_without_inspection() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (name, raw) in [
        ("pier", PIER),
        ("glass", include_str!("fixtures/harlowe-compatibility.twee")),
    ] {
        let path = root.path().join(format!("{name}.twee"));
        let output = root.path().join(format!("{name}.html"));
        fs::write(&path, raw)?;
        let story = TwineSource::open(&path)?;
        let changes = if name == "pier" {
            edit(&story)
        } else {
            BTreeMap::new()
        };
        let review = story.review_harlowe(&path, &changes)?;
        let mut modified = changes.clone();
        modified.insert(story.passages()[0].name.clone(), "changed".into());
        assert!(
            story
                .export_harlowe_html(&path, &output, &modified, &review)
                .is_err()
        );
        assert!(!output.exists());
        let test = story.harlowe_player_html(
            &path,
            &changes,
            &review,
            Some(story.metadata()["start"].as_str().unwrap()),
        )?;
        assert!(test.contains("options=\"debug\"") && test.contains("__qtVisit"));
        story.export_harlowe_html(&path, &output, &changes, &review)?;
        let html = fs::read_to_string(&output)?;
        assert!(!html.contains("__qtVisit"));
        let returned = TwineSource::open(&output)?;
        assert_eq!(returned.metadata()["ifid"], story.metadata()["ifid"]);
        if name == "pier" {
            assert_eq!(body(&returned, "Signal Gate"), changes["Signal Gate"]);
        } else {
            assert_eq!(review.scripts(), ["Observatory Script"]);
            assert!(
                returned
                    .scripts()
                    .iter()
                    .any(|s| s.contains("observatoryScript"))
            );
        }
        assert!(
            story
                .export_harlowe_html(&path, &output, &changes, &review)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&output)?, html);
    }
    Ok(())
}

#[test]
fn harlowe_media_does_not_read_hidden_or_parent_files_or_break_style_boundaries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("story");
    fs::create_dir_all(root.join(".qt"))?;
    for path in [dir.path().join("secret.png"), root.join(".qt/secret.png")] {
        fs::write(path, b"private, invalid image")?;
    }
    let path = root.join("source.twee");
    let input = PIER.replace(
        "The harbour is quiet.",
        r#"<img src="https://example.invalid/remote.png">
<img data-src="absent.png">"#,
    ) + r#"
:: Native CSS [stylesheet]
tw-story::before { content: "</StYlE><script>privateBoundary()</script>"; }
tw-sidebar { opacity: .8; background: url("https://example.invalid/bg.png"); }
"#;
    fs::write(&path, &input)?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = source.review_harlowe(&path, &edits)?;
    assert_eq!(review.files().count(), 0);
    assert!(
        review
            .dependencies()
            .iter()
            .any(|s| s.contains("remote.png"))
    );
    for (name, reference) in [
        ("Quay", r#"<img src="../secret.png">"#),
        ("Quay", r#"<img src=".qt/secret.png">"#),
        (
            "Native CSS",
            r#"tw-story { background: url("../secret.png"); }"#,
        ),
    ] {
        let changes = BTreeMap::from([(name.to_owned(), reference.to_owned())]);
        let error = source
            .review_harlowe(&path, &changes)
            .err()
            .expect("must reject private media");
        assert!(error.to_string().contains("visible story folder"));
    }
    let output = root.join("story.html");
    source.export_harlowe_html(&path, &output, &edits, &review)?;
    let html = fs::read_to_string(&output)?;
    assert!(
        !html
            .to_lowercase()
            .contains("</style><script>privateboundary()")
    );
    assert!(html.contains(r#"<\/StYlE><script>privateBoundary()<\/script>"#));
    assert!(!html.contains("private, invalid image"));
    let reopened = TwineSource::open(&output)?;
    assert!(
        reopened
            .scripts()
            .iter()
            .all(|s| !s.contains("privateBoundary"))
    );
    assert_eq!(fs::read_to_string(&path)?, input);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.png"), root.join("redirect.png"))?;
        let changes =
            BTreeMap::from([("Quay".to_owned(), r#"<img src="redirect.png">"#.to_owned())]);
        assert!(source.review_harlowe(&path, &changes).is_err());
    }
    Ok(())
}
