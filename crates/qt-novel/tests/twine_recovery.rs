use anyhow::Result;
use qt_novel::{PassageEdit, TwineDraft, TwineRecovery, TwineSource};
use std::{collections::BTreeMap, fs, sync::Arc};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

fn draft(source: TwineSource, path: std::path::PathBuf) -> TwineDraft {
    TwineDraft {
        source: Arc::new(source),
        path,
        selected: 0,
        edits: BTreeMap::new(),
        exported: None,
    }
}

#[test]
fn leases_are_exclusive_scoped_and_clear_is_explicit() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let store = tmp.path().join("recovery");
    fs::create_dir(&root)?;
    fs::create_dir(&store)?;
    let path = root.join("story.twee");
    fs::write(&path, ORIGINAL)?;
    let recovery = TwineRecovery::open(&store, &root, "project-one")?;
    assert!(recovery.load()?.is_none());
    assert!(TwineRecovery::open(&store, &root, "project-one").is_err());
    let other = TwineRecovery::open(&store, &root, "project-two")?;
    let mut current = draft(TwineSource::open(&path)?, path.clone());
    let body = current
        .source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    current
        .edits
        .insert("Quay".into(), body.replace("lantern", "torch"));
    recovery.save(&current)?;
    assert!(other.load()?.is_none());
    let mut outside = draft(TwineSource::open(&path)?, tmp.path().join("outside.twee"));
    outside.selected = 0;
    assert!(recovery.save(&outside).is_err());
    drop(recovery);
    fs::remove_file(&path)?;
    let reopened = TwineRecovery::open(&store, &root, "project-one")?;
    let recovered = reopened.load()?.unwrap();
    assert_eq!(recovered.path, path);
    assert!(recovered.edits["Quay"].contains("torch"));
    reopened.clear()?;
    assert!(reopened.load()?.is_none());
    Ok(())
}

#[test]
fn multipart_rename_recovery_preserves_order_and_selected_identity() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let store = tmp.path().join("recovery");
    fs::create_dir(&root)?;
    fs::create_dir(&store)?;
    let boundary = ORIGINAL.find(":: Gate [").unwrap();
    let first = root.join("first.twee");
    let second = root.join("second.twee");
    fs::write(&first, ORIGINAL[..boundary].trim_end())?;
    fs::write(&second, &ORIGINAL[boundary..])?;
    let source = TwineSource::open_parts(&[first.clone(), second.clone()])?;
    let gate_id = source
        .passages()
        .iter()
        .find(|p| p.name == "Gate")
        .unwrap()
        .id
        .clone();
    let body = source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    let edits = BTreeMap::from([("Quay".into(), body.replace("lantern", "torch"))]);
    let (source, edits) = source.arrange(
        &edits,
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "Arch".into(),
        },
    )?;
    let mut current = draft(source, first.clone());
    current.selected = current
        .source
        .passages()
        .iter()
        .position(|p| p.name == "Arch")
        .unwrap();
    current.edits = edits;
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    recovery.save(&current)?;
    drop(recovery);
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    let loaded = recovery.load()?.unwrap();
    assert_eq!(loaded.source.parts(), [first, second.clone()]);
    assert_eq!(loaded.source.source_file("Arch"), Some(second.as_path()));
    assert_eq!(loaded.source.passages()[loaded.selected].id, gate_id);
    assert_eq!(loaded.source.passages()[loaded.selected].name, "Arch");
    assert!(loaded.edits["Quay"].contains("torch"));
    assert!(
        loaded
            .source
            .edited_twee(&loaded.edits)?
            .sugarcube()
            .is_ok()
    );
    Ok(())
}

#[test]
fn exported_revision_becomes_the_common_base_for_later_overlap() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let store = tmp.path().join("recovery");
    fs::create_dir(&root)?;
    fs::create_dir(&store)?;
    let path = root.join("story.twee");
    fs::write(&path, ORIGINAL)?;
    let source = TwineSource::open(&path)?;
    let quay = source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    let mut current = draft(source, path.clone());
    current
        .edits
        .insert("Quay".into(), quay.replace("lantern", "torch"));
    current.exported = Some(Arc::new(current.source.edited_twee(&current.edits)?));
    current
        .edits
        .insert("Quay".into(), quay.replace("lantern", "lamp"));
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    recovery.save(&current)?;
    drop(recovery);
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    let restored = recovery.load()?.unwrap().from_export()?;
    let exported_body = restored
        .source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    assert!(exported_body.contains("torch"));
    assert!(restored.edits["Quay"].contains("lamp"));
    let local = restored.edits;
    fs::write(&path, ORIGINAL.replace("lantern", "beacon"))?;
    let incoming = restored.source.open_revision(&path)?;
    let plan = restored.source.reimport(incoming, &local)?;
    assert_eq!(plan.conflicts(), ["Quay"]);
    let (original_body, local_body) = plan.conflict_bodies("Quay").unwrap();
    assert!(original_body.contains("torch"));
    assert!(local_body.contains("lamp"));
    let incoming_body = &plan
        .incoming()
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body;
    assert!(incoming_body.contains("beacon"));
    Ok(())
}

#[test]
fn malformed_or_replaced_recovery_never_overwrites_other_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    let store = tmp.path().join("recovery");
    fs::create_dir(&root)?;
    fs::create_dir(&store)?;
    let path = root.join("story.twee");
    fs::write(&path, ORIGINAL)?;
    let current = draft(TwineSource::open(&path)?, path);
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    recovery.save(&current)?;
    let record = store.join("project.twine.json");
    fs::write(&record, "{broken")?;
    assert!(recovery.load().is_err());
    assert!(recovery.save(&current).is_err());
    assert!(recovery.clear().is_err());
    assert_eq!(fs::read_to_string(&record)?, "{broken");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        fs::remove_file(&record)?;
        let victim = tmp.path().join("private.txt");
        fs::write(&victim, "private")?;
        symlink(&victim, &record)?;
        assert!(recovery.load().is_err());
        assert!(recovery.save(&current).is_err());
        assert_eq!(fs::read_to_string(victim)?, "private");
    }
    Ok(())
}

#[test]
fn private_harlowe_route_pins_are_scoped_and_compare_and_swap() -> anyhow::Result<()> {
    use qt_novel::{
        TwineDraft, TwineRecovery, TwineRouteEvidence, TwineRoutePin, TwineRouteRecord, TwineSource,
    };
    use std::{collections::BTreeMap, sync::Arc};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    let store = temp.path().join("story-memory");
    std::fs::create_dir_all(&root)?;
    let path = root.join("story.twee");
    let input = include_str!("fixtures/harlowe-roundtrip.twee");
    std::fs::write(&path, input)?;
    let mut draft = TwineDraft {
        source: Arc::new(TwineSource::open(&path)?),
        path: path.clone(),
        selected: 0,
        edits: BTreeMap::new(),
        exported: None,
    };
    let review = draft.source.review_harlowe(&path, &draft.edits)?;
    let revision = draft.route_revision(&review)?;
    let pin = TwineRoutePin {
        revision: revision.clone(),
        sequence: "a".repeat(64),
    };
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    assert!(recovery.route_pin(&draft)?.is_none());
    recovery.update_route_pin(&draft, None, Some(&pin))?;
    let record = fs::read_dir(&store)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let bytes = fs::read_to_string(&record)?;
    for private in [
        "story.twee",
        "Quay",
        "lantern",
        draft.source.metadata()["ifid"].as_str().unwrap(),
    ] {
        assert!(!bytes.contains(private));
    }
    assert!(recovery.update_route_pin(&draft, None, Some(&pin)).is_err());
    let mut invalid = pin.clone();
    invalid.sequence = "NOT-A-DIGEST".into();
    assert!(
        recovery
            .update_route_pin(&draft, Some(&pin), Some(&invalid))
            .is_err()
    );
    let other_path = root.join("other.twee");
    std::fs::write(&other_path, input)?;
    let other = TwineDraft {
        path: other_path,
        ..draft.clone()
    };
    assert!(recovery.route_pin(&other)?.is_none());
    let legacy = TwineRouteRecord {
        pin: pin.clone(),
        evidence: None,
    };
    assert_eq!(recovery.route_record(&draft)?, Some(legacy.clone()));
    let evidence = TwineRouteEvidence {
        visit: 63,
        state: 7,
        span: [65024, 65536],
        passage: "b".repeat(64),
        quote: "c".repeat(64),
    };
    let full = TwineRouteRecord {
        pin: pin.clone(),
        evidence: Some(evidence.clone()),
    };
    recovery.update_route_record(&draft, Some(&legacy), Some(&full))?;
    assert_eq!(recovery.route_record(&draft)?, Some(full.clone()));
    assert!(recovery.route_record(&other)?.is_none());
    assert!(recovery.update_route_pin(&draft, Some(&pin), None).is_err());
    {
        use qt_novel::{TwineRouteClaim, TwineRouteMemory};
        let matched = TwineRouteMemory {
            record: full.clone(),
            claim: None,
        };
        assert_eq!(recovery.route_memory(&draft)?, Some(matched.clone()));
        let pending = TwineRouteMemory {
            claim: Some(TwineRouteClaim {
                property: "Signal".into(),
                value: "The lamp is lit".into(),
                approved: false,
            }),
            ..matched.clone()
        };
        let mut approved = pending.clone();
        approved.claim.as_mut().unwrap().approved = true;
        let mut invalid = pending.clone();
        invalid.claim.as_mut().unwrap().property = "bad\nproperty".into();
        assert!(
            recovery
                .update_route_memory(&draft, Some(&matched), Some(&invalid))
                .is_err()
        );
        assert!(
            recovery
                .update_route_memory(&draft, Some(&matched), Some(&approved))
                .is_err()
        );
        assert!(
            recovery
                .update_route_memory(&other, Some(&matched), Some(&pending))
                .is_err()
        );
        recovery.update_route_memory(&draft, Some(&matched), Some(&pending))?;
        assert_eq!(recovery.route_memory(&draft)?, Some(pending.clone()));
        let stored = fs::read(&record)?;
        let mut tampered: serde_json::Value = serde_json::from_slice(&stored)?;
        tampered["version"] = 1.into();
        fs::write(&record, serde_json::to_vec(&tampered)?)?;
        assert!(recovery.route_memory(&draft).is_err());
        fs::write(&record, stored)?;
        assert!(
            recovery
                .update_route_memory(&draft, Some(&matched), Some(&approved))
                .is_err()
        );
        assert!(
            recovery
                .update_route_record(&draft, Some(&full), None)
                .is_err()
        );
        assert!(recovery.update_route_pin(&draft, Some(&pin), None).is_err());
        let mut changed = approved.clone();
        changed.claim.as_mut().unwrap().value = "Changed".into();
        assert!(
            recovery
                .update_route_memory(&draft, Some(&pending), Some(&changed))
                .is_err()
        );
        let mut changed = approved.clone();
        changed.record.pin.sequence = "d".repeat(64);
        assert!(
            recovery
                .update_route_memory(&draft, Some(&pending), Some(&changed))
                .is_err()
        );
        recovery.update_route_memory(&draft, Some(&pending), Some(&approved))?;
        assert_eq!(recovery.route_memory(&draft)?, Some(approved.clone()));
        assert!(
            recovery
                .update_route_memory(&draft, Some(&approved), Some(&pending))
                .is_err()
        );
        recovery.update_route_memory(&draft, Some(&approved), Some(&matched))?;
        assert_eq!(recovery.route_memory(&draft)?, Some(matched));
    }
    assert!(
        recovery
            .update_route_record(&draft, Some(&legacy), None)
            .is_err()
    );
    let mut invalids = Vec::new();
    let mut bad = evidence.clone();
    bad.visit = 64;
    invalids.push(bad);
    let mut bad = evidence.clone();
    bad.state = 8;
    invalids.push(bad);
    let mut bad = evidence.clone();
    bad.span = [2, 2];
    invalids.push(bad);
    let mut bad = evidence.clone();
    bad.span = [0, 513];
    invalids.push(bad);
    let mut bad = evidence.clone();
    bad.span = [65536, 65537];
    invalids.push(bad);
    let mut bad = evidence.clone();
    bad.quote = "Raw private prose".into();
    invalids.push(bad);
    let mut bad = evidence;
    bad.passage = "A".repeat(64);
    invalids.push(bad);
    for evidence in invalids {
        let replacement = TwineRouteRecord {
            pin: pin.clone(),
            evidence: Some(evidence),
        };
        assert!(
            recovery
                .update_route_record(&draft, Some(&full), Some(&replacement))
                .is_err()
        );
        assert_eq!(recovery.route_record(&draft)?, Some(full.clone()));
    }
    let private_bytes = fs::read_to_string(&record)?;
    assert!(!private_bytes.contains("Raw private prose"));
    let mut malformed: serde_json::Value = serde_json::from_str(&private_bytes)?;
    malformed["evidence"]["quote"] = "secret".into();
    fs::write(&record, serde_json::to_vec(&malformed)?)?;
    assert!(recovery.route_record(&draft).is_err());
    assert!(
        recovery
            .update_route_record(&draft, Some(&full), None)
            .is_err()
    );
    fs::write(&record, private_bytes)?;
    recovery.update_route_record(&draft, Some(&full), Some(&legacy))?;
    draft.edits.insert("Quay".into(), "Changed prose.".into());
    let changed_review = draft.source.review_harlowe(&path, &draft.edits)?;
    assert_ne!(draft.route_revision(&changed_review)?, revision);
    assert_eq!(recovery.route_pin(&draft)?, Some(pin.clone()));
    drop(recovery);
    let recovery = TwineRecovery::open(&store, &root, "project")?;
    assert_eq!(recovery.route_pin(&draft)?, Some(pin.clone()));
    recovery.update_route_pin(&draft, Some(&pin), None)?;
    assert!(recovery.route_pin(&draft)?.is_none());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&path, &record)?;
        assert!(recovery.update_route_pin(&draft, None, Some(&pin)).is_err());
    }
    assert_eq!(std::fs::read_to_string(path)?, input);
    Ok(())
}

#[test]
fn recovery_selection_follows_working_unicode_text_and_preserves_direction() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("story.twee");
    fs::write(&path, ORIGINAL)?;
    let mut draft = draft(TwineSource::open(&path)?, path.clone());
    let name = draft.source.passages()[0].name.clone();
    draft.edits.insert(name.clone(), "霧🎐é".into());
    let store = tmp.path().join("private");
    fs::create_dir(&store)?;
    let open = || TwineRecovery::open(&store, tmp.path(), "project-one");
    open()?.save_with_selection(&draft, Some([3, 1]))?;
    fs::remove_file(path)?;
    let recovery = open()?;
    let (restored, selection) = recovery.load_with_selection()?.unwrap();
    assert_eq!(selection, Some([3, 1]));
    assert_eq!(restored.edits[&name], "霧🎐é");
    assert!(!restored.current_on_disk().unwrap_or(false));
    recovery.save_with_selection(&draft, Some([4, 0]))?;
    assert_eq!(recovery.load_with_selection()?.unwrap().1, None);
    recovery.save(&draft)?;
    assert_eq!(recovery.load_with_selection()?.unwrap().1, None);
    Ok(())
}
