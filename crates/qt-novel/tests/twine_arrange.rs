use anyhow::Result;
use qt_novel::{PassageEdit, TwineSource};
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

#[test]
fn arrange_preserves_links_identity_and_pending_text() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("source.twee");
    fs::write(&path, ORIGINAL)?;
    let source = TwineSource::open(&path)?;
    let gate_id = source
        .passages()
        .iter()
        .find(|p| p.name == "Gate")
        .unwrap()
        .id
        .clone();
    let quay = source
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body
        .clone();
    let pending = BTreeMap::from([("Quay".into(), quay.replace("lantern", "lantern 🗝"))]);
    let (source, edits) = source.arrange(
        &pending,
        PassageEdit::Create {
            name: "Lookout".into(),
            x: 42,
            y: 80,
        },
    )?;
    let (source, edits) = source.arrange(
        &edits,
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "Harbour Gate".into(),
        },
    )?;
    assert_eq!(
        source
            .passages()
            .iter()
            .find(|p| p.name == "Harbour Gate")
            .unwrap()
            .id,
        gate_id
    );
    let (source, edits) = source.arrange(
        &edits,
        PassageEdit::Tags {
            name: "Lookout".into(),
            tags: vec!["outlook".into()],
        },
    )?;
    let (source, edits) = source.arrange(
        &edits,
        PassageEdit::Position {
            name: "Lookout".into(),
            x: 200,
            y: 300,
        },
    )?;
    let (source, edits) = source.arrange(&edits, PassageEdit::Start("Lookout".into()))?;
    let (source, edits) = source.arrange(
        &edits,
        PassageEdit::Connect {
            from: "Lookout".into(),
            to: "Quay".into(),
            label: "Descend".into(),
        },
    )?;
    let merged = source.edited_twee(&edits)?;
    let quay = &merged
        .passages()
        .iter()
        .find(|p| p.name == "Quay")
        .unwrap()
        .body;
    let gate = &merged
        .passages()
        .iter()
        .find(|p| p.name == "Harbour Gate")
        .unwrap()
        .body;
    assert!(quay.contains("lantern 🗝"));
    assert!(quay.contains("Search the wreck") && quay.contains("Walk past"));
    assert!(quay.contains("Harbour Gate"));
    assert!(gate.contains("<<if $key and $coins >= 2>>"));
    assert!(gate.contains("Circle the harbour") && gate.contains("Harbour Gate"));
    let lookout = merged
        .passages()
        .iter()
        .find(|p| p.name == "Lookout")
        .unwrap();
    assert_eq!(lookout.tags, ["outlook"]);
    assert_eq!(lookout.metadata["position"], "200,300");
    assert!(lookout.body.contains("Descend"));
    assert_eq!(merged.metadata()["start"], "Lookout");
    let dest = tmp.path().join("arranged.twee");
    source.export_edited(&path, &dest, &edits)?;
    let reopened = TwineSource::open(&dest)?;
    assert_eq!(reopened.metadata()["start"], "Lookout");
    assert!(reopened.sugarcube().is_ok());
    fs::write(&path, format!("{ORIGINAL}\n"))?;
    assert!(
        source
            .export_edited(&path, &tmp.path().join("stale.twee"), &edits)
            .is_err()
    );
    Ok(())
}

#[test]
fn invalid_arrangements_are_rejected_and_structural_reimport_keeps_text() -> Result<()> {
    let base = TwineSource::parse(ORIGINAL)?;
    let empty = BTreeMap::new();
    for action in [
        PassageEdit::Create {
            name: "Quay".into(),
            x: 0,
            y: 0,
        },
        PassageEdit::Create {
            name: ":: injected".into(),
            x: 0,
            y: 0,
        },
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "Quay".into(),
        },
        PassageEdit::Tags {
            name: "Gate".into(),
            tags: vec!["bad]tag".into()],
        },
        PassageEdit::Start("Missing".into()),
        PassageEdit::Connect {
            from: "Quay".into(),
            to: "Missing".into(),
            label: "Go".into(),
        },
    ] {
        assert!(base.arrange(&empty, action).is_err());
    }
    let local = BTreeMap::from([(
        "Quay".into(),
        base.passages()
            .iter()
            .find(|p| p.name == "Quay")
            .unwrap()
            .body
            .replace("lantern", "lantern 🗝"),
    )]);
    let (arranged, retained) = base.arrange(
        &local,
        PassageEdit::Position {
            name: "Gate".into(),
            x: 123,
            y: 456,
        },
    )?;
    let tmp = tempfile::tempdir()?;
    let incoming_path = tmp.path().join("incoming.twee");
    fs::write(
        &incoming_path,
        ORIGINAL.replace("The key snaps", "The brass key snaps"),
    )?;
    let merge = arranged.reimport(TwineSource::open(&incoming_path)?, &retained)?;
    assert!(merge.conflicts().is_empty());
    let result = merge.resolve(&incoming_path, &BTreeMap::new())?;
    let merged = merge.incoming().edited_twee(&result)?;
    assert_eq!(
        merged
            .passages()
            .iter()
            .find(|p| p.name == "Gate")
            .unwrap()
            .metadata["position"],
        "123,456"
    );
    assert!(
        arranged
            .reimport(
                TwineSource::parse(&ORIGINAL.replace("300,200", "700,800"))?,
                &retained
            )
            .is_err()
    );
    assert!(
        merged
            .passages()
            .iter()
            .find(|p| p.name == "Quay")
            .unwrap()
            .body
            .contains("lantern 🗝")
    );
    assert!(
        merged
            .passages()
            .iter()
            .find(|p| p.name == "Open")
            .unwrap()
            .body
            .contains("The brass key snaps")
    );
    Ok(())
}

#[test]
fn rename_keeps_bare_link_display_and_conditional_prose() -> Result<()> {
    let source = TwineSource::parse(&ORIGINAL.replace("[[Walk past->Gate]]", "[[Gate]]"))?;
    let (renamed, edits) = source.arrange(
        &BTreeMap::new(),
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "New Gate".into(),
        },
    )?;
    let edited = renamed.edited_twee(&edits)?;
    let story = edited.sugarcube()?;
    let mut player = story.player();
    assert_eq!(player.page().choices, ["Search the wreck", "Gate"]);
    player.choose(1)?;
    assert_eq!(player.page().passage, "New Gate");
    assert!(
        player
            .page()
            .prose
            .contains("Your pocket holds only a scrap of rope.")
    );
    player.choose(0)?;
    assert_eq!(player.page().passage, "New Gate");
    Ok(())
}

#[test]
fn retargets_only_typed_targets_and_preserves_empty_headers() -> Result<()> {
    let text=format!("{ORIGINAL}\n:: Extra\nGate. [[Gate|Gate]] [[Gate<-Gate]] [[ Gate ]] [[Gate->Gate]]\n:: Empty\n:: Last").replace('\n',"\r\n");
    let original = TwineSource::parse(&text)?;
    let edits = BTreeMap::from([
        ("Empty".into(), "First".into()),
        ("Last".into(), "Last sentence.".into()),
    ]);
    let (source, local) = original.arrange(
        &edits,
        PassageEdit::Rename {
            from: "Gate".into(),
            to: "Porte 🗝".into(),
        },
    )?;
    let final_text = source.edited_twee(&local)?;
    assert!(final_text.original().contains(
        "Gate. [[Gate|Porte 🗝]] [[Porte 🗝<-Gate]] [[ Gate->Porte 🗝 ]] [[Gate->Porte 🗝]]"
    ));
    assert!(
        final_text
            .original()
            .ends_with(":: Empty\r\nFirst\r\n:: Last\r\nLast sentence.")
    );
    Ok(())
}

#[test]
fn structural_replay_does_not_redirect_a_rename_to_a_reused_name() -> Result<()> {
    let base = TwineSource::parse(ORIGINAL)?;
    let (draft, edits) = base.arrange(
        &BTreeMap::new(),
        PassageEdit::Rename {
            from: "Open".into(),
            to: "Exit".into(),
        },
    )?;
    let replaced = ORIGINAL
        .replace(":: Open ", ":: Original ending ")
        .replace("\"Open\"", "\"Original ending\"");
    let incoming = TwineSource::parse(&format!("{replaced}\n:: Open\nA different ending."))?;
    assert!(draft.reimport(incoming, &edits).is_err());
    Ok(())
}
