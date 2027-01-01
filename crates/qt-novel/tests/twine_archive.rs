use anyhow::Result;
use qt_novel::TwineArchive;
use std::{collections::BTreeMap, fs};

const A: &str = "11111111-2222-4333-8444-555555555555";
const B: &str = "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE";

fn story(id: &str, prose: &str) -> String {
    format!(
        r#"<tw-storydata name="Shared title" startnode="1" format="SugarCube" format-version="2.37.3" ifid="{id}">
<tw-passagedata pid="1" name="Start" tags="" position="0,0">{prose} [[Go-&gt;End]]</tw-passagedata>
<tw-passagedata pid="2" name="End" tags="ending">The end.</tw-passagedata>
</tw-storydata>"#
    )
}

#[test]
fn archive_indexes_real_boundaries_and_selects_only_one_identity() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("library.html");
    let fake = r#"<!-- <tw-storydata name="Fake" ifid="bad"></tw-storydata> -->
<script>const x = '<tw-storydata name="Fake" ifid="bad"></tw-storydata>';</script>
<style>/* <tw-storydata name="Fake" ifid="bad"></tw-storydata> */</style>"#;
    let html = format!(
        "{fake}{}{}",
        story(A, "Public café"),
        story(B, "SIBLINGSECRET").replace(
            "<tw-passagedata pid=\"1\"",
            "<script>SIBLINGCODE</script><style>SIBLINGSTYLE</style><tw-passagedata pid=\"1\""
        )
    );
    fs::write(&path, &html)?;
    let archive = TwineArchive::open(&path)?;
    assert_eq!(archive.entries().len(), 2);
    assert_eq!(archive.entries()[0].title, archive.entries()[1].title);
    let selected = archive.select(&path, A)?;
    assert_eq!(selected.metadata()["ifid"], A);
    assert!(!selected.original().contains("SIBLINGSECRET"));
    assert!(selected.scripts().is_empty() && selected.styles().is_empty());
    assert!(selected.sugarcube().is_ok());
    let dest = tmp.path().join("export.twee");
    selected.export_edited(&path, &dest, &BTreeMap::new())?;
    let exported = fs::read_to_string(&dest)?;
    assert!(exported.contains("Public café"));
    assert!(!exported.contains("SIBLINGSECRET") && !exported.contains(B));
    assert!(archive.select(&path, "missing").is_err());
    fs::write(&path, format!("{html}\n"))?;
    assert!(archive.select(&path, A).is_err());
    assert!(
        selected
            .export_edited(&path, &tmp.path().join("stale.twee"), &BTreeMap::new())
            .is_err()
    );
    Ok(())
}

#[test]
fn rejects_duplicate_ids_and_malformed_story_nesting() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("library.html");
    for html in [
        format!(
            "{}{}",
            story(B, "One"),
            story(&B.to_ascii_lowercase(), "Two")
        ),
        format!("{}{}", story(A, "One"), story(A, "Two")),
        story(A, "One").replace("</tw-storydata>", &story(B, "Nested")),
        story(A, "One").replace("</tw-storydata>", ""),
        format!("{} </tw-storydata>", story(A, "One")),
    ] {
        fs::write(&path, html)?;
        assert!(TwineArchive::open(&path).is_err());
    }
    Ok(())
}

#[test]
fn revision_reselects_by_ifid_after_reorder_and_rejects_stale_apply() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("library.html");
    fs::write(
        &path,
        format!("{}{}", story(A, "Original"), story(B, "SIBLINGSECRET")),
    )?;
    let selected = TwineArchive::open(&path)?.select(&path, A)?;
    let local_body = selected
        .passages()
        .iter()
        .find(|p| p.name == "Start")
        .unwrap()
        .body
        .replace("Original", "Local edit");
    let local = BTreeMap::from([("Start".into(), local_body)]);
    fs::write(
        &path,
        format!("{}{}", story(B, "SIBLINGSECRET"), story(A, "Incoming")),
    )?;
    let incoming = selected.open_revision(&path)?;
    assert_eq!(incoming.metadata()["ifid"], A);
    let plan = selected.reimport(incoming, &local)?;
    assert_eq!(plan.conflicts(), ["Start"]);
    let decisions = BTreeMap::from([("Start".into(), qt_novel::TwineResolution::Local)]);
    let edits = plan.resolve(&path, &decisions)?;
    assert!(edits["Start"].contains("Local edit"));
    let dest = tmp.path().join("selected.twee");
    plan.source().export_edited(&path, &dest, &edits)?;
    assert!(!fs::read_to_string(dest)?.contains("SIBLINGSECRET"));
    fs::write(
        &path,
        format!("{}{}", story(A, "Incoming"), story(B, "SIBLINGSECRET")),
    )?;
    assert!(plan.resolve(&path, &decisions).is_err());
    Ok(())
}
