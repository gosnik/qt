use anyhow::Result;
use qt_novel::{TwineResolution, TwineSource};
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

fn body(source: &TwineSource, name: &str) -> String {
    source
        .passages()
        .iter()
        .find(|p| p.name == name)
        .unwrap()
        .body
        .clone()
}

#[test]
fn reimport_merges_disjoint_edits_and_preserves_incoming_layout() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("incoming.twee");
    let incoming = ORIGINAL
        .replace("100,200", "120,240")
        .replace("The key snaps", "The brass key snaps");
    fs::write(&path, &incoming)?;
    let base = TwineSource::parse(ORIGINAL)?;
    let local = BTreeMap::from([(
        "Quay".into(),
        body(&base, "Quay").replace("lantern", "Café lantern 🗝"),
    )]);
    let incoming = TwineSource::open(&path)?;
    let merge = base.reimport(incoming, &local)?;
    assert!(merge.conflicts().is_empty());
    let edits = merge.resolve(&path, &BTreeMap::new())?;
    let source = TwineSource::open(&path)?;
    let edited = source.edited_twee(&edits)?;
    assert!(body(&edited, "Quay").contains("Café lantern 🗝"));
    assert!(body(&edited, "Open").contains("The brass key snaps"));
    assert_eq!(
        edited
            .passages()
            .iter()
            .find(|p| p.name == "Quay")
            .unwrap()
            .metadata["position"],
        "120,240"
    );
    let dest = tmp.path().join("merged.twee");
    source.export_edited(&path, &dest, &edits)?;
    let story = TwineSource::open(&dest)?.sugarcube()?;
    let mut player = story.player();
    assert_eq!(player.page().choices, ["Search the wreck", "Walk past"]);
    player.choose(0)?;
    assert_eq!(player.page().passage, "Gate");
    assert_eq!(
        player.page().variables.get("key"),
        Some(&serde_json::json!(true))
    );
    let mut other = story.player();
    other.choose(1)?;
    assert_eq!(other.page().passage, "Gate");
    assert_eq!(
        other.page().variables.get("key"),
        Some(&serde_json::json!(false))
    );
    Ok(())
}

#[test]
fn conflicts_require_exact_decisions_and_current_incoming_file() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("incoming.twee");
    let incoming_text = ORIGINAL.replace("A lantern shines", "A beacon shines");
    fs::write(&path, &incoming_text)?;
    let base = TwineSource::parse(ORIGINAL)?;
    let local_body = body(&base, "Quay").replace("A lantern shines", "A torch shines");
    let local = BTreeMap::from([("Quay".into(), local_body.clone())]);
    let merge = base.reimport(TwineSource::open(&path)?, &local)?;
    assert_eq!(merge.conflicts(), ["Quay"]);
    assert!(merge.resolve(&path, &BTreeMap::new()).is_err());
    for (choice, expected) in [
        (TwineResolution::Local, "A torch shines"),
        (TwineResolution::Incoming, "A beacon shines"),
        (
            TwineResolution::Edited(local_body.replace("A torch shines", "A lamp shines")),
            "A lamp shines",
        ),
    ] {
        let decisions = BTreeMap::from([("Quay".into(), choice)]);
        let edits = merge.resolve(&path, &decisions)?;
        let edited = TwineSource::open(&path)?.edited_twee(&edits)?;
        assert!(body(&edited, "Quay").contains(expected));
    }
    let bad = BTreeMap::from([(
        "Quay".into(),
        TwineResolution::Edited(":: Injected\nBad".into()),
    )]);
    assert!(merge.resolve(&path, &bad).is_err());
    let extra = BTreeMap::from([
        ("Quay".into(), TwineResolution::Local),
        ("Gate".into(), TwineResolution::Incoming),
    ]);
    assert!(merge.resolve(&path, &extra).is_err());
    fs::write(&path, format!("{incoming_text}\n"))?;
    assert!(
        merge
            .resolve(
                &path,
                &BTreeMap::from([("Quay".into(), TwineResolution::Local)])
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn identical_changes_and_incompatible_or_removed_passages() -> Result<()> {
    let base = TwineSource::parse(ORIGINAL)?;
    let changed = ORIGINAL.replace("A lantern shines", "A beacon shines");
    let incoming = TwineSource::parse(&changed)?;
    let local = BTreeMap::from([("Quay".into(), body(&incoming, "Quay"))]);
    assert!(base.reimport(incoming, &local)?.conflicts().is_empty());
    for changed in [
        ORIGINAL.replace(
            "FCC145A7-F132-4D4D-B10E-8876CC2CD3F0",
            "11111111-1111-1111-1111-111111111111",
        ),
        ORIGINAL.replace("SugarCube", "Harlowe"),
    ] {
        assert!(
            base.reimport(TwineSource::parse(&changed)?, &local)
                .is_err()
        );
    }
    let removed = ORIGINAL.replace(":: Open [ending]", ":: Other [ending]");
    let local = BTreeMap::from([(
        "Open".into(),
        body(&base, "Open").replace("The key", "The lock"),
    )]);
    assert!(
        base.reimport(TwineSource::parse(&removed)?, &local)
            .is_err()
    );
    Ok(())
}

#[test]
fn route_map_includes_hidden_branches_and_distinct_parallel_links() -> Result<()> {
    let text = ORIGINAL.replace(
        "<<set $key to false>><</link>><</if>>",
        "<<set $key to false>><</link>><<else>>[[Wait->Gate]]<</if>>",
    );
    let story = TwineSource::parse(&text)?.sugarcube()?;
    let quay = story.routes("Quay");
    assert_eq!(quay.len(), 2);
    assert!(quay.iter().all(|link| link.target == "Gate"));
    assert_eq!(quay[0].effects, ["$key = true", "$coins += 1"]);
    assert!(quay[1].effects.is_empty());
    let gate = story.routes("Gate");
    assert_eq!(gate[0].conditions[0].as_ref(), "$key and $coins >= 2");
    assert_eq!(gate[1].conditions[0].as_ref(), "not ($key and $coins >= 2)");
    assert_eq!(gate[2].target, "Gate");
    assert!(gate[2].conditions.is_empty());
    Ok(())
}

fn renamed_gate() -> String {
    ORIGINAL
        .replace(":: Gate [", ":: Arch [")
        .replace("->Gate]]", "->Arch]]")
        .replace("\"Gate\">>", "\"Arch\">>")
}

#[test]
fn explicit_rename_retains_local_bodies_and_retargets_parallel_and_self_links() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("incoming.twee");
    let incoming = renamed_gate();
    fs::write(&path, &incoming)?;
    let base = TwineSource::parse(ORIGINAL)?;
    let gate_id = base
        .passages()
        .iter()
        .find(|p| p.name == "Gate")
        .unwrap()
        .id
        .clone();
    let edits = BTreeMap::from([
        (
            "Quay".into(),
            body(&base, "Quay").replace("lantern", "lantern 🗝"),
        ),
        (
            "Gate".into(),
            body(&base, "Gate").replace("Coins:", "Your coins:"),
        ),
    ]);
    let renames = BTreeMap::from([("Gate".into(), "Arch".into())]);
    let plan = base.reimport_with_renames(TwineSource::open(&path)?, &edits, &renames)?;
    assert!(plan.conflicts().is_empty(), "{:?}", plan.conflicts());
    assert_eq!(
        plan.source()
            .passages()
            .iter()
            .find(|p| p.name == "Arch")
            .unwrap()
            .id,
        gate_id
    );
    let merged = plan.resolve(&path, &BTreeMap::new())?;
    let arch = merged.get("Arch").unwrap();
    let quay = merged.get("Quay").unwrap();
    assert!(arch.contains("Your coins:") && arch.contains("\"Arch\">>"));
    assert!(quay.contains("lantern 🗝") && quay.contains("\"Arch\">>") && quay.contains("->Arch]]"));
    assert!(arch.contains("Circle the harbour") && arch.contains("Unlock"));
    let mut next = incoming.replace("The key snaps", "The brass key snaps");
    let next_path = tmp.path().join("next.twee");
    fs::write(&next_path, &next)?;
    let again = plan
        .source()
        .reimport(TwineSource::open(&next_path)?, &merged)?;
    assert!(again.conflicts().is_empty());
    let edits = again.resolve(&next_path, &BTreeMap::new())?;
    assert!(edits["Arch"].contains("Your coins:"));
    next.push('\n');
    fs::write(&next_path, next)?;
    assert!(again.resolve(&next_path, &BTreeMap::new()).is_err());
    Ok(())
}

#[test]
fn renamed_conflicts_use_new_names_and_reject_ambiguous_mappings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("incoming.twee");
    let incoming = renamed_gate().replace("A brass key weighs", "A brass key drags");
    fs::write(&path, &incoming)?;
    let base = TwineSource::parse(ORIGINAL)?;
    let local = BTreeMap::from([(
        "Gate".into(),
        body(&base, "Gate").replace("A brass key weighs", "A heavy key weighs"),
    )]);
    let plan = base.reimport_with_renames(
        TwineSource::open(&path)?,
        &local,
        &BTreeMap::from([("Gate".into(), "Arch".into())]),
    )?;
    assert_eq!(plan.conflicts(), ["Arch"]);
    assert!(
        plan.resolve(
            &path,
            &BTreeMap::from([("Gate".into(), TwineResolution::Local)])
        )
        .is_err()
    );
    let resolved = plan.resolve(
        &path,
        &BTreeMap::from([("Arch".into(), TwineResolution::Local)]),
    )?;
    assert!(resolved["Arch"].contains("A heavy key"));
    fs::write(&path, format!("{incoming}\n"))?;
    assert!(
        plan.resolve(
            &path,
            &BTreeMap::from([("Arch".into(), TwineResolution::Incoming)])
        )
        .is_err()
    );

    for mapping in [
        BTreeMap::from([("Unknown".into(), "Arch".into())]),
        BTreeMap::from([("Gate".into(), "Missing".into())]),
        BTreeMap::from([
            ("Gate".into(), "Arch".into()),
            ("Quay".into(), "Arch".into()),
        ]),
    ] {
        assert!(
            base.reimport_with_renames(TwineSource::parse(&incoming)?, &local, &mapping)
                .is_err()
        );
    }
    let retained = format!("{incoming}\n:: Gate\nAn unrelated gate.\n");
    assert!(
        base.reimport_with_renames(
            TwineSource::parse(&retained)?,
            &local,
            &BTreeMap::from([("Gate".into(), "Arch".into())])
        )
        .is_err()
    );
    Ok(())
}
