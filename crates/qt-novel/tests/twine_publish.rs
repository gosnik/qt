use anyhow::Result;
use qt_novel::TwineSource;
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

#[test]
fn publish_edited_sugarcube_preserves_metadata_and_escapes_data() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("source.twee");
    let dest = tmp.path().join("published.html");
    let title = "Harbour \"notes\" \\ & </script>";
    let text = ORIGINAL.replace("The Lantern Gate", title);
    fs::write(&path, &text)?;
    fs::write(tmp.path().join("private.txt"), "PRIVATE NEIGHBOR")?;
    let source = TwineSource::open(&path)?;
    let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
    let edited = quay
        .body
        .replace("A lantern shines", "🌊 {{STORY_DATA}} & a lantern shines");
    let edits = BTreeMap::from([("Quay".into(), edited.clone())]);
    source.export_sugarcube_html(&path, &dest, &edits)?;
    let html = fs::read_to_string(&dest)?;
    assert!(!html.contains("PRIVATE NEIGHBOR"));
    let published = TwineSource::open(&dest)?;
    assert_eq!(published.title(), title);
    for key in [
        "ifid",
        "format",
        "format-version",
        "start",
        "zoom",
        "tag-colors",
    ] {
        assert_eq!(published.metadata()[key], source.metadata()[key], "{key}");
    }
    for original in source.passages() {
        let p = published
            .passages()
            .iter()
            .find(|p| p.name == original.name)
            .unwrap();
        assert_eq!(p.tags, original.tags);
        for key in ["position", "size"] {
            if !original.metadata[key].is_null() {
                assert_eq!(p.metadata[key], original.metadata[key]);
            }
        }
        if original.name != "Quay" {
            assert_eq!(p.body, original.body, "{}", original.name);
        }
    }
    let p = published
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap();
    assert_eq!(p.body.trim(), edited.trim());
    let story = published.sugarcube()?;
    let mut player = story.player();
    assert_eq!(player.page().passage, "Quay");
    player.choose(0)?;
    assert_eq!(player.page().passage, "Gate");
    assert_eq!(
        player.page().variables.get("key"),
        Some(&serde_json::json!(true))
    );
    assert!(source.export_sugarcube_html(&path, &dest, &edits).is_err());
    assert_eq!(fs::read_to_string(&dest)?, html);
    fs::write(&path, format!("{text}\n"))?;
    let stale = tmp.path().join("stale.html");
    assert!(source.export_sugarcube_html(&path, &stale, &edits).is_err());
    assert!(!stale.exists());
    Ok(())
}

#[test]
fn publish_rejects_special_and_private_passages() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("source.twee");
    let dest = tmp.path().join("published.html");
    for tag in [
        "script",
        "stylesheet",
        "widget",
        "init",
        "annotation",
        "Twine.private",
        "Twine.image",
        "Twine.audio",
    ] {
        let bad = format!("{ORIGINAL}\n:: Extra [{tag}]\nwindow.evil = true;\n");
        fs::write(&path, &bad)?;
        let source = TwineSource::open(&path)?;
        assert!(
            source
                .export_sugarcube_html(&path, &dest, &BTreeMap::new())
                .is_err(),
            "{tag}"
        );
        assert!(!dest.exists());
    }
    Ok(())
}
