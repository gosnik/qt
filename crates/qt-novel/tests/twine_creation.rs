use anyhow::Result;
use qt_novel::{TwineFormat, TwineSource};
use std::fs;

#[test]
fn creates_and_reopens_both_native_formats_without_touching_other_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let plain = root.join("draft.md");
    let existing = root.join("existing.twee");
    fs::write(&plain, "Plain draft 🌊\n")?;
    fs::write(&existing, "Original story bytes\n")?;
    let sugar_path = root.join("sugar.twee");
    let harlowe_path = root.join("harlowe.twee");
    let sugar = TwineSource::create_sugarcube(&sugar_path, " Café at dusk ")?;
    let harlowe = TwineSource::create_harlowe(&harlowe_path, "Le café")?;
    for (path, source, format, title, name, version) in [
        (
            &sugar_path,
            &sugar,
            TwineFormat::SugarCube2373,
            "Café at dusk",
            "SugarCube",
            "2.37.3",
        ),
        (
            &harlowe_path,
            &harlowe,
            TwineFormat::Harlowe339,
            "Le café",
            "Harlowe",
            "3.3.9",
        ),
    ] {
        let reopened = TwineSource::open(path)?;
        assert_eq!(source.original(), fs::read_to_string(path)?);
        assert_eq!(source.original(), reopened.original());
        assert_eq!(reopened.title(), title);
        assert_eq!(reopened.format(), format);
        assert_eq!(reopened.metadata()["format"], name);
        assert_eq!(reopened.metadata()["format-version"], version);
        assert_eq!(reopened.metadata()["start"], "Start");
        assert_eq!(reopened.passages().len(), 1);
        assert_eq!(reopened.passages()[0].name, "Start");
        let ifid = reopened.metadata()["ifid"].as_str().unwrap();
        assert_eq!(ifid.len(), 36);
        assert_eq!(&ifid[14..15], "4");
        assert!(["8", "9", "A", "B"].contains(&&ifid[19..20]));
        assert_eq!(ifid.bytes().filter(|b| *b == b'-').count(), 4);
    }
    assert_ne!(sugar.metadata()["ifid"], harlowe.metadata()["ifid"]);
    assert_eq!(fs::read_to_string(plain)?, "Plain draft 🌊\n");
    assert_eq!(fs::read_to_string(existing)?, "Original story bytes\n");
    Ok(())
}

#[test]
fn creation_rejects_invalid_titles_paths_and_collisions_without_partial_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let target = root.join("new.twee");
    for title in ["", "  ", ":: forged", "two\nlines", "bad\ttitle"] {
        assert!(TwineSource::create_sugarcube(&target, title).is_err());
        assert!(!target.exists());
    }
    assert!(TwineSource::create_sugarcube(&root.join("wrong.md"), "Story").is_err());
    assert!(TwineSource::create_sugarcube(&root.join("missing/new.twee"), "Story").is_err());
    fs::write(&target, "preserve existing\n")?;
    assert!(TwineSource::create_sugarcube(&target, "Story").is_err());
    assert!(TwineSource::create_harlowe(&target, "Story").is_err());
    assert_eq!(fs::read_to_string(&target)?, "preserve existing\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root, root.join("link"))?;
        assert!(TwineSource::create_sugarcube(&root.join("link/other.twee"), "Story").is_err());
        assert!(!root.join("other.twee").exists());
    }
    assert_eq!(fs::read_dir(root)?.count(), if cfg!(unix) { 2 } else { 1 });
    Ok(())
}
