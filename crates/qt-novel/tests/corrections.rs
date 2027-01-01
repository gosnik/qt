use anyhow::Result;
use qt_novel::writer_profile::{self, Corrections, DraftPin, Profile};
use std::{fs, path::PathBuf};

#[test]
fn unicode_selection_uses_character_offsets_and_rejects_outside_edits() -> Result<()> {
    let original = "🌊 Éva said quietly. 終";
    let pin = DraftPin::capture(PathBuf::from("draft.md"), original, Some([2, 19]))?;
    assert!(pin.compare("🌊 Éva said softly. 終").is_ok());
    assert!(pin.compare("X Éva said softly. 終").is_err());
    assert!(pin.compare("🌊 Éva said softly. X").is_err());
    assert!(DraftPin::capture(PathBuf::from("draft.md"), original, Some([0, 999])).is_err());
    Ok(())
}

#[test]
fn repeated_corrections_are_scoped_private_and_revision_checked() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let a = "She said quietly. She said quietly.";
    let b = "She said quietly.";
    fs::write(root.join("a.md"), a)?;
    fs::write(root.join("b.md"), b)?;
    let mut corrections = Corrections::default();
    let pin = DraftPin::capture(PathBuf::from("a.md"), a, None)?;
    let saved = "She said softly. She said softly.";
    fs::write(root.join("a.md"), saved)?;
    corrections.record(pin.compare(saved)?)?;
    let once = corrections.candidates();
    corrections.record(pin.compare(saved)?)?;
    let repeated = corrections.candidates();
    assert_eq!(once.len(), repeated.len());
    assert_eq!(
        once.iter().map(|c| c.count).collect::<Vec<_>>(),
        repeated.iter().map(|c| c.count).collect::<Vec<_>>()
    );
    let pin_b = DraftPin::capture(PathBuf::from("b.md"), b, None)?;
    fs::write(root.join("b.md"), "She said softly.")?;
    corrections.record(pin_b.compare("She said softly.")?)?;
    let candidates = corrections.candidates();
    let candidate = candidates
        .iter()
        .find(|c| c.before.contains("quietly") && c.after.contains("softly"))
        .unwrap();
    let evidence = candidate.evidence("Prefer precise speech modifiers", true)?;
    assert!(!evidence.is_empty());
    let profile = writer_profile::save(
        root,
        None,
        Profile {
            avoid: "Prefer precise speech modifiers".into(),
            sources: evidence.clone(),
            ..Default::default()
        },
    )?;
    let stored = fs::read_to_string(root.join(".qt/novelist/writer-style.json"))?;
    assert!(!stored.contains("She said quietly."));
    assert!(!stored.contains("She said softly."));
    assert!(!profile.guidance().contains("a.md"));
    assert!(!profile.guidance().contains("b.md"));
    let source = evidence
        .iter()
        .find(|e| e.path == std::path::Path::new("a.md"))
        .unwrap();
    assert!(source.matches(saved, None));
    assert!(!source.matches("Changed later", None));
    Ok(())
}
