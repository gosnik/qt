use anyhow::Result;
use qt_novel::{PassageEdit, TwineSource};
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

fn split(root: &std::path::Path) -> Result<Vec<std::path::PathBuf>> {
    let boundary = ORIGINAL.find(":: Gate [").unwrap();
    let first = root.join("first.twee");
    let second = root.join("second.twee");
    fs::write(
        &first,
        format!("\u{feff}{}", ORIGINAL[..boundary].trim_end()),
    )?;
    fs::write(&second, format!("\u{feff}{}", &ORIGINAL[boundary..]))?;
    Ok(vec![first, second])
}

#[test]
fn parts_preserve_provenance_and_cross_file_links_through_rename() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = split(tmp.path())?;
    let source = TwineSource::open_parts(&paths)?;
    assert_eq!(source.parts(), paths);
    assert_eq!(source.source_file("Quay"), Some(paths[0].as_path()));
    assert_eq!(source.source_file("Gate"), Some(paths[1].as_path()));
    assert!(source.source_file("missing").is_none());
    let story = source.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    assert_eq!(player.page().passage, "Gate");
    let (renamed, edits) = source.arrange(
        &BTreeMap::new(),
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "Arch".into(),
        },
    )?;
    assert_eq!(renamed.source_file("Arch"), Some(paths[1].as_path()));
    assert_eq!(renamed.source_file("Quay"), Some(paths[0].as_path()));
    let dest = tmp.path().join("out.twee");
    renamed.export_edited(&paths[0], &dest, &edits)?;
    let output = fs::read_to_string(&dest)?;
    assert!(!output.contains(&tmp.path().to_string_lossy().to_string()));
    assert!(!output.contains("first.twee") && !output.contains("second.twee"));
    let reopened = TwineSource::open(&dest)?.sugarcube()?;
    let mut player = reopened.player();
    player.choose(0)?;
    assert_eq!(player.page().passage, "Arch");
    player.choose(0)?;
    assert_eq!(player.page().passage, "Arch");
    Ok(())
}

#[test]
fn duplicate_and_invalid_parts_are_reported_without_partial_export() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = split(tmp.path())?;
    fs::write(&paths[1], ":: Quay\nDuplicate passage.\n")?;
    let err = format!("{:#}", TwineSource::open_parts(&paths).unwrap_err());
    assert!(
        err.contains("first.twee") && err.contains("second.twee"),
        "{err}"
    );
    fs::write(&paths[1], "not a Twee fragment")?;
    assert!(TwineSource::open_parts(&paths).is_err());
    assert!(TwineSource::open_parts(&[]).is_err());
    #[cfg(unix)]
    {
        let link = tmp.path().join("linked.twee");
        std::os::unix::fs::symlink(&paths[0], &link)?;
        assert!(TwineSource::open_parts(&[link, paths[1].clone()]).is_err());
    }
    Ok(())
}

#[test]
fn changing_nonfirst_part_invalidates_export_and_reimport_apply() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = split(tmp.path())?;
    let base = TwineSource::open_parts(&paths)?;
    let quay = base
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    let local = BTreeMap::from([("Quay".into(), quay.replace("lantern", "torch"))]);
    let incoming = base.open_revision(&paths[0])?;
    let plan = base.reimport(incoming, &local)?;
    let original = fs::read_to_string(&paths[1])?;
    fs::write(
        &paths[1],
        original.replace("The key snaps", "The brass key snaps"),
    )?;
    assert!(plan.resolve(&paths[0], &BTreeMap::new()).is_err());
    let dest = tmp.path().join("stale.twee");
    assert!(
        plan.source()
            .export_edited(&paths[0], &dest, &local)
            .is_err()
    );
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn moving_a_header_between_files_requires_review_even_with_identical_text() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = [tmp.path().join("start.tw"), tmp.path().join("end.tw")];
    let gate = ORIGINAL.find(":: Gate [").unwrap();
    let open = ORIGINAL.find(":: Open [").unwrap();
    fs::write(&paths[0], &ORIGINAL[..gate])?;
    fs::write(&paths[1], &ORIGINAL[gate..])?;
    let base = TwineSource::open_parts(&paths)?;
    fs::write(&paths[0], &ORIGINAL[..open])?;
    fs::write(&paths[1], &ORIGINAL[open..])?;
    let incoming = base.open_revision(&paths[0])?;
    assert_eq!(base.original(), incoming.original());
    assert!(!base.same_disk_revision(&incoming));
    assert!(
        base.export_edited(&paths[0], &tmp.path().join("stale.twee"), &BTreeMap::new())
            .is_err()
    );
    let plan = base.reimport(incoming, &BTreeMap::new())?;
    assert!(
        plan.changes()
            .iter()
            .any(|label| label.contains("Gate") && label.contains("2 → 1"))
    );
    assert_eq!(plan.source().source_file("Gate"), Some(paths[0].as_path()));
    Ok(())
}
