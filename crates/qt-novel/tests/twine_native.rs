use qt_novel::TwineSource;
use serde_json::json;
use sha2::{Digest, Sha256};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");
const RETURNED: &str = include_str!("fixtures/sugarcube-returned.twee");
const PUBLISHED: &str = include_str!("fixtures/sugarcube-storydata.html");

fn equivalent(input: &str) -> anyhow::Result<()> {
    let source = TwineSource::parse(input)?;
    let reference = TwineSource::parse(ORIGINAL)?;
    assert_eq!(source.original(), input);
    assert_eq!(source.title(), reference.title());
    for key in [
        "start",
        "ifid",
        "format",
        "format-version",
        "tag-colors",
        "zoom",
    ] {
        assert_eq!(source.metadata()[key], reference.metadata()[key], "{key}");
    }
    assert_eq!(source.passages().len(), reference.passages().len());
    for expected in reference.passages() {
        let p = source
            .passages()
            .iter()
            .find(|p| p.name == expected.name)
            .unwrap();
        if input.starts_with("::") {
            assert_eq!(p.source_range(), p.body_range);
        } else {
            let span = p.source_range().expect("HTML passage source");
            assert!(input[..span.start].ends_with('>'));
            assert!(input[span.end..].starts_with("</tw-passagedata>"));
            assert!(p.body_range.is_none());
        }
        assert_eq!(p.id, expected.id);
        assert_eq!(p.tags, expected.tags);
        for key in ["position", "size"] {
            if !expected.metadata[key].is_null() {
                assert_eq!(p.metadata[key], expected.metadata[key]);
            }
        }
        assert_eq!(p.body, expected.body, "{}", p.name);
    }
    Ok(())
}

#[test]
fn twine_stock_sources_preserve_link_setters_identity_and_map() -> anyhow::Result<()> {
    let trace: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/sugarcube-original.json"))?;
    assert_eq!(trace["sha256"], format!("{:x}", Sha256::digest(ORIGINAL)));
    equivalent(RETURNED)?;
    equivalent(PUBLISHED)?;
    if let Some(path) = std::env::var_os("QT_TWINE_REFERENCE_HTML") {
        equivalent(&std::fs::read_to_string(path)?)?;
    }
    Ok(())
}

#[test]
fn native_source_retains_special_passages_and_byte_ranges() -> anyhow::Result<()> {
    let text=format!("\u{feff}{}\n:: Secret [Twine.private] {{\"custom\":42}}\nCafé 🗝\n:: Boot [script]\nthrow 1;",ORIGINAL.replace("\"zoom\":", "\"unknown\": [1], \"zoom\":")).replace('\n',"\r\n");
    let s = TwineSource::parse(&text)?;
    assert_eq!(s.metadata()["unknown"], json!([1]));
    assert_eq!(s.passages()[5].metadata["custom"], 42);
    for p in s.passages() {
        assert_eq!(p.body, text[p.body_range.clone().unwrap()]);
    }
    let html = format!(
        "<script>outside()</script>{}<script>runtime()</script>",
        PUBLISHED
            .replace("</script>", "inside()</script>")
            .replace("</style>", "a { color: red; }</style>")
            .replace("tags=\"opening\"", "tags=\"Twine.private\"")
    );
    let s = TwineSource::parse(&html)?;
    assert_eq!(s.scripts(), ["inside()"]);
    assert_eq!(s.styles(), ["a { color: red; }"]);
    assert!(s.passages().iter().any(|p| p.tags == ["Twine.private"]));
    Ok(())
}

#[test]
fn ambiguous_sources_fail_before_conversion() {
    for bad in [
        PUBLISHED.repeat(2),
        PUBLISHED.replacen("</tw-passagedata>", "</tw-passagedata hidden>", 1),
        PUBLISHED.replacen("</tw-passagedata>", "<!-- hidden --></tw-passagedata>", 1),
        PUBLISHED.replacen("</tw-passagedata>", "<!DOCTYPE html></tw-passagedata>", 1),
        PUBLISHED.replace("pid=\"4\"", "pid=\"3\""),
        PUBLISHED.replace("startnode=\"3\"", "startnode=\"9\""),
        format!("{ORIGINAL}\n:: Gate\nAgain"),
        ORIGINAL.replace(":: Quay", ":: Elsewhere"),
    ] {
        assert!(TwineSource::parse(&bad).is_err());
    }
}

#[test]
fn native_edits_preserve_source_and_three_coin_threshold() -> anyhow::Result<()> {
    use std::{collections::BTreeMap, fs};
    let tmp = tempfile::tempdir()?;
    for (index, input) in [ORIGINAL, PUBLISHED, RETURNED].into_iter().enumerate() {
        let path = tmp.path().join(format!("source-{index}"));
        fs::write(&path, input)?;
        let source = TwineSource::open(&path)?;
        let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
        let body = quay
            .body
            .replace("A lantern shines", "🌊 Café: a lantern shines");
        let edits = BTreeMap::from([("Quay".into(), body.clone())]);
        let edited = source.edited_twee(&edits)?;
        for key in [
            "ifid",
            "format",
            "format-version",
            "start",
            "zoom",
            "tag-colors",
        ] {
            assert_eq!(edited.metadata()[key], source.metadata()[key], "{key}");
        }
        assert_eq!(
            edited
                .passages()
                .iter()
                .find(|p| p.name == "Quay")
                .unwrap()
                .body
                .trim(),
            body.trim()
        );
        for passage in source.passages().iter().filter(|p| p.name != "Quay") {
            let other = edited
                .passages()
                .iter()
                .find(|p| p.name == passage.name)
                .unwrap();
            assert_eq!(other.body, passage.body);
            for key in ["position", "size"] {
                if !passage.metadata[key].is_null() {
                    assert_eq!(
                        other.metadata[key], passage.metadata[key],
                        "{} {key}",
                        passage.name
                    );
                }
            }
            assert_eq!(other.tags, passage.tags);
        }
        let dest = tmp.path().join(format!("edited-{index}.twee"));
        source.export_edited(&path, &dest, &edits)?;
        assert!(source.export_edited(&path, &dest, &edits).is_err());
        let reopened = TwineSource::open(&dest)?;
        let story = reopened.sugarcube()?;
        let mut player = story.player();
        player.choose(0)?;
        assert!(!player.page().choices.iter().any(|c| c == "Unlock"));
        player.choose(0)?;
        assert!(player.page().choices.iter().any(|c| c == "Unlock"));
        assert_eq!(player.page().variables.get("coins"), Some(&json!(2)));
        fs::write(&path, format!("{input}\n"))?;
        assert!(
            source
                .export_edited(&path, &tmp.path().join("stale.twee"), &edits)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn native_edits_reject_injection_and_exclude_neighbors() -> anyhow::Result<()> {
    use std::{collections::BTreeMap, fs};
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("source.twee");
    fs::write(&path, ORIGINAL)?;
    fs::write(tmp.path().join("private.md"), "PRIVATE neighbor")?;
    let source = TwineSource::open(&path)?;
    let body = source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    for bad in [
        format!("{body}\n:: Injected\nsecret"),
        body.replace("<<set $key to true>>", "<<set $unknown to true>>"),
        body.replace("<<set $key to true>>", "<<run evil()>>"),
    ] {
        let edits = BTreeMap::from([("Quay".into(), bad)]);
        assert!(source.edited_twee(&edits).is_err());
        assert!(
            source
                .export_edited(&path, &tmp.path().join("bad.twee"), &edits)
                .is_err()
        );
    }
    let edits = BTreeMap::from([("Quay".into(), body.replace("lantern", "torch"))]);
    let dest = tmp.path().join("out.twee");
    source.export_edited(&path, &dest, &edits)?;
    assert!(!fs::read_to_string(&dest)?.contains("PRIVATE neighbor"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = tmp.path().join("link.twee");
        symlink(&path, &link)?;
        assert!(
            source
                .export_edited(&link, &tmp.path().join("linked.twee"), &edits)
                .is_err()
        );
        let target = tmp.path().join("target");
        symlink(&target, tmp.path().join("out-link.twee"))?;
        assert!(
            source
                .export_edited(&path, &tmp.path().join("out-link.twee"), &edits)
                .is_err()
        );
        assert!(!target.exists());
    }
    Ok(())
}

#[test]
fn edited_source_preserves_three_coin_guard() -> anyhow::Result<()> {
    use std::collections::BTreeMap;
    let source = TwineSource::parse(ORIGINAL)?;
    let gate = source
        .passages()
        .iter()
        .find(|p| p.name == "Gate")
        .unwrap()
        .body
        .replace("$coins >= 2", "$coins >= 3");
    let quay = source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .replace("lantern", "lanterne 🗝");
    let edited = source.edited_twee(&BTreeMap::from([
        ("Gate".into(), gate),
        ("Quay".into(), quay),
    ]))?;
    let story = edited.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    player.choose(0)?;
    assert!(!player.page().choices.iter().any(|c| c == "Unlock"));
    player.choose(0)?;
    let page = player.page();
    assert_eq!(page.variables.get("coins"), Some(&serde_json::json!(3)));
    assert!(page.choices.iter().any(|c| c == "Unlock"));
    Ok(())
}

#[test]
fn source_ranges_identify_original_encoded_passage_bodies() -> anyhow::Result<()> {
    let twee = TwineSource::parse(ORIGINAL)?;
    for passage in twee.passages() {
        assert_eq!(passage.source_range(), passage.body_range);
        assert_eq!(&ORIGINAL[passage.source_range().unwrap()], passage.body);
    }
    let stock = TwineSource::parse(PUBLISHED)?;
    for passage in stock.passages() {
        assert!(passage.body_range.is_none());
        let encoded = &PUBLISHED[passage.source_range().unwrap()];
        if passage.name == "Quay" {
            assert!(encoded.contains("&lt;&lt;link"));
        }
    }

    let start = PUBLISHED.find("<tw-passagedata pid=\"3\"").unwrap();
    let end =
        start + PUBLISHED[start..].find("</tw-passagedata>").unwrap() + "</tw-passagedata>".len();
    let encoded = "\u{feff}🌊 Café &amp; salt\r\n&lt;hello&gt;";
    let replacement = format!(
        r#"<Tw-PaSsAgEdAtA data-note="a > b" pid="3" name="Quay" tags="opening" position="100,200" size="100,100">{encoded}</Tw-PaSsAgEdAtA>"#
    );
    let mut html = PUBLISHED.to_owned();
    html.replace_range(start..end, &replacement);
    html = html.replace("You leave the lantern burning behind the gate.", "");
    let fake = r#"<!-- <tw-passagedata pid="99" name="Fake">wrong</tw-passagedata> -->
<script>const fake = '<tw-passagedata pid="98" name="Fake">wrong</tw-passagedata>';</script>
"#;
    html = format!("{fake}{html}");
    let source = TwineSource::parse(&html)?;
    let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
    assert!(quay.body_range.is_none());
    assert_eq!(&html[quay.source_range().unwrap()], encoded);
    assert_eq!(
        quay.body.replace("\r\n", "\n"),
        "\u{feff}🌊 Café & salt\n<hello>"
    );
    let closed = source
        .passages()
        .iter()
        .find(|p| p.name == "Closed")
        .unwrap();
    let empty = closed.source_range().unwrap();
    assert!(empty.is_empty());
    assert!(source.passages().iter().all(|p| p.name != "Fake"));
    Ok(())
}
