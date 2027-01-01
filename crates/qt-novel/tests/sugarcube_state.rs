use anyhow::Result;
use qt_novel::{TwineSource, sugarcube::StateValue};
use std::{collections::BTreeMap, fs};

const ORIGINAL: &str = include_str!("fixtures/sugarcube-roundtrip.twee");

#[test]
fn typed_guard_and_effect_edits_preserve_parallel_routes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("story.twee");
    let input = ORIGINAL.replace(
        "[[Leave->Closed]]",
        "<<link \"Circle the harbour\" \"Gate\">><<set $coins to $coins + 2>><</link>>\r\n[[Leave->Closed]]",
    );
    fs::write(&path, &input)?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let form = source.state_form("Gate", &edits)?;
    let mut values: Vec<_> = form.fields().iter().map(|f| f.value.clone()).collect();
    let mut minimum = false;
    let mut increment = false;
    for value in &mut values {
        match value {
            StateValue::Minimum(name, n) if name == "coins" => {
                assert_eq!(*n, 2);
                *n = 3;
                minimum = true;
            }
            StateValue::Counter(n) if *n == 2 => {
                *n = 4;
                increment = true;
            }
            _ => {}
        }
    }
    assert!(minimum && increment);
    let updated = form.apply(&source, &path, &edits, &values)?;
    let edited = source.edited_twee(&updated)?;
    let gate = &edited
        .passages()
        .iter()
        .find(|p| p.name == "Gate")
        .unwrap()
        .body;
    assert!(gate.contains("$coins >= 3"));
    assert!(gate.contains("$coins + 4"));
    let story = edited.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    assert_eq!(player.page().variables["coins"], 1);
    let choices = player.page().choices;
    let circles: Vec<_> = choices
        .iter()
        .enumerate()
        .filter(|(_, c)| *c == "Circle the harbour")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(circles.len(), 2);
    let checkpoint = player.save();
    player.choose(circles[0])?;
    assert_eq!(player.page().variables["coins"], 2);
    assert!(!player.page().choices.iter().any(|c| c == "Unlock"));
    let mut alternate = story.resume(&checkpoint)?;
    alternate.choose(circles[1])?;
    assert_eq!(alternate.page().variables["coins"], 5);
    let unlock = alternate
        .page()
        .choices
        .iter()
        .position(|c| c == "Unlock")
        .unwrap();
    alternate.choose(unlock)?;
    assert_eq!(alternate.page().variables["key"], false);
    assert_eq!(fs::read_to_string(&path)?, input);
    Ok(())
}

#[test]
fn initializer_and_form_validation_are_source_bound() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("story.twee");
    fs::write(&path, ORIGINAL)?;
    let source = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let init = source.state_form("StoryInit", &edits)?;
    let mut values: Vec<_> = init.fields().iter().map(|f| f.value.clone()).collect();
    assert!(values.iter().any(|v| matches!(v, StateValue::Flag(false))));
    assert!(values.iter().any(|v| matches!(v, StateValue::Counter(0))));
    for value in &mut values {
        match value {
            StateValue::Flag(flag) => *flag = true,
            StateValue::Counter(n) => *n = 3,
            _ => {}
        }
    }
    let updated = init.apply(&source, &path, &edits, &values)?;
    let story = source.edited_twee(&updated)?.sugarcube()?;
    assert_eq!(story.player().page().variables["key"], true);
    assert_eq!(story.player().page().variables["coins"], 3);
    let mut invalid = values.clone();
    invalid[0] = StateValue::Requires("unknown".into());
    assert!(init.apply(&source, &path, &edits, &invalid).is_err());
    let gate = source.state_form("Gate", &edits)?;
    let mut guard: Vec<_> = gate.fields().iter().map(|f| f.value.clone()).collect();
    let item = guard
        .iter_mut()
        .find(|v| matches!(v, StateValue::Requires(_)))
        .unwrap();
    *item = StateValue::Requires("undeclared".into());
    assert!(gate.apply(&source, &path, &edits, &guard).is_err());
    let mut changed = edits.clone();
    changed.insert("Quay".into(), "Changed draft".into());
    assert!(init.apply(&source, &path, &changed, &values).is_err());
    assert_eq!(fs::read_to_string(&path)?, ORIGINAL);
    fs::write(&path, format!("{ORIGINAL}\n"))?;
    assert!(init.apply(&source, &path, &edits, &values).is_err());
    Ok(())
}

#[test]
fn state_form_follows_exact_tokens_and_rejects_repartitioned_sources() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let paths = [tmp.path().join("a.tw"), tmp.path().join("b.tw")];
    let text = ORIGINAL
        .replace(
            "<<set $key to false>>\n",
            "<<set $key to false>>\n<<set $lit to true>>\n<<set $other to 3>>\n",
        )
        .replace(
            "<<if $key and $coins >= 2>>",
            "⚓ 2\r\n<<if $key and $coins  >=   2>>",
        );
    let split = |name: &str| -> Result<TwineSource> {
        let at = text.find(name).unwrap();
        fs::write(&paths[0], &text[..at])?;
        fs::write(&paths[1], &text[at..])?;
        TwineSource::open_parts(&paths)
    };
    let source = split(":: Gate [")?;
    let edits = BTreeMap::new();
    let form = source.state_form("Gate", &edits)?;
    let mut values: Vec<_> = form.fields().iter().map(|f| f.value.clone()).collect();
    values[1] = StateValue::Requires("lit".into());
    values[2] = StateValue::Minimum("other".into(), -12);
    let changed = form.apply(&source, &paths[0], &edits, &values)?;
    let edited = source.edited_twee(&changed)?;
    assert_eq!(
        edited.original(),
        text.replace("$key and $coins  >=   2", "$lit and $other  >=   -12")
    );
    let moved = split(":: Open [")?;
    assert_eq!(source.original(), moved.original());
    assert!(form.apply(&moved, &paths[0], &edits, &values).is_err());
    let invalid = BTreeMap::from([("Gate".to_owned(), "<<run something()>>".to_owned())]);
    assert!(source.state_form("Gate", &invalid).is_err());
    Ok(())
}
