use anyhow::Result;
use qt_novel::TwineSource;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

const SOURCE: &str = include_str!("fixtures/sugarcube-inventory.twee");
const REFERENCE: &str = include_str!("fixtures/sugarcube-inventory.json");
const COUNT_SOURCE: &str = include_str!("fixtures/sugarcube-count.twee");
const COUNT_REFERENCE: &str = include_str!("fixtures/sugarcube-count.json");

fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trace(input: &str, reference: &str) -> Result<()> {
    let source = TwineSource::parse(input)?;
    let story = source.sugarcube()?;
    let expected: Value = serde_json::from_str(reference)?;
    let mut player = story.player();
    let mut checkpoint = String::new();
    for (i, visit) in expected["trace"].as_array().unwrap().iter().enumerate() {
        match visit["action"].as_str().unwrap() {
            "Start" => {}
            "Back" => assert!(player.back()),
            "Resume" => player = story.resume(&checkpoint)?,
            "Restart" => player = story.player(),
            label => {
                if label == "Unlock" {
                    checkpoint = player.save();
                }
                let index = player
                    .page()
                    .choices
                    .iter()
                    .position(|c| c == label)
                    .unwrap_or_else(|| panic!("missing {label} at visit {i}"));
                player.choose(index)?;
            }
        }
        let page = player.page();
        assert_eq!(page.passage, visit["passage"], "visit {i}");
        assert_eq!(
            words(&page.prose),
            words(visit["prose"].as_str().unwrap()),
            "visit {i}"
        );
        assert_eq!(
            page.choices,
            serde_json::from_value::<Vec<String>>(visit["choices"].clone())?,
            "visit {i}"
        );
        assert_eq!(page.choices.is_empty(), visit["ending"], "visit {i}");
        assert_eq!(page.variables.get("bag"), Some(&visit["bag"]), "visit {i}");
        assert_eq!(
            page.variables.get("coins"),
            Some(&visit["coins"]),
            "visit {i}"
        );
    }
    Ok(())
}

fn roundtrip(input: &str, reference: &str, variant: &str) -> Result<()> {
    trace(input, reference)?;
    if let Some(path) = std::env::var_os(format!("QT_TWINE_{variant}_HTML")) {
        let path = std::path::PathBuf::from(path);
        trace(&fs::read_to_string(&path)?, reference)?;
        trace(
            &fs::read_to_string(path.with_file_name("returned.twee"))?,
            reference,
        )?;
    }
    if let Some(path) = std::env::var_os(format!("QT_TWINE_{variant}_EXPORT")) {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("story.twee");
        fs::write(&file, input)?;
        TwineSource::parse(input)?.export_sugarcube_html(
            &file,
            Path::new(&path),
            &BTreeMap::new(),
        )?;
        trace(&fs::read_to_string(path)?, reference)?;
        assert_eq!(fs::read_to_string(file)?, input);
    }
    Ok(())
}

#[test]
fn inventory_matches_stock_twelve_visits_and_roundtrip() -> Result<()> {
    roundtrip(SOURCE, REFERENCE, "INVENTORY")
}

#[test]
fn inventory_count_matches_stock_and_roundtrip() -> Result<()> {
    trace(
        include_str!("fixtures/sugarcube-count-returned.twee"),
        COUNT_REFERENCE,
    )?;
    roundtrip(COUNT_SOURCE, COUNT_REFERENCE, "COUNT")
}

#[test]
fn starting_inventory_matches_stock_and_temporary_tests() -> Result<()> {
    let input = include_str!("fixtures/sugarcube-packed.twee");
    let reference = include_str!("fixtures/sugarcube-packed.json");
    trace(
        include_str!("fixtures/sugarcube-packed-returned.twee"),
        reference,
    )?;
    roundtrip(input, reference, "PACKED")?;
    let tagged = input.replace(":: StoryInit", ":: Kit [init]");
    let story = TwineSource::parse(&tagged)?.sugarcube()?;
    let values = story.player().page().variables;
    assert_eq!(values["bag"], json!(["rope", "Compass_2"]));
    assert_eq!(story.inventory_items()["bag"], ["Compass_2", "key", "rope"]);
    assert_eq!(
        story.test_from("Gate", &values)?.player().page().variables,
        values
    );
    Ok(())
}

#[test]
fn inventory_replacement_matches_stock_and_roundtrip() -> Result<()> {
    let input = include_str!("fixtures/sugarcube-replace.twee");
    let reference = include_str!("fixtures/sugarcube-replace.json");
    let story = TwineSource::parse(input)?.sugarcube()?;
    assert_eq!(
        story.inventory_items()["bag"],
        ["Compass_2", "Map_7", "key", "rope", "token"]
    );
    let routes = story.routes("Gate");
    let unlock = routes.iter().find(|route| route.label == "Unlock").unwrap();
    assert_eq!(unlock.effects, [r#"$bag = ["token", "Map_7"]"#]);
    let names = (0..62).map(|i| format!(r#""item{i}""#)).collect::<Vec<_>>();
    let over = input.replace(r#""token", "Map_7""#, &names.join(", "));
    assert!(TwineSource::parse(&over)?.sugarcube().is_err());
    trace(
        include_str!("fixtures/sugarcube-replace-returned.twee"),
        reference,
    )?;
    roundtrip(input, reference, "REPLACE")
}

#[test]
fn inventory_reset_matches_stock_and_roundtrip() -> Result<()> {
    let input = include_str!("fixtures/sugarcube-reset.twee");
    let reference = include_str!("fixtures/sugarcube-reset.json");
    trace(
        include_str!("fixtures/sugarcube-reset-returned.twee"),
        reference,
    )?;
    roundtrip(input, reference, "RESET")
}

#[test]
fn initial_items_are_bounded_together_with_later_acquisitions() -> Result<()> {
    let names = (0..64).map(|i| format!(r#""item{i}""#)).collect::<Vec<_>>();
    let list = |n| format!("[{}]", names[..n].join(", "));
    let with = |literal: &str| TwineSource::parse(&SOURCE.replace("[]", literal))?.sugarcube();
    with(&list(63))?;
    for bad in [
        list(64).as_str(),
        r#"["key","key"]"#,
        r#"["key",]"#,
        r#"["bad name"]"#,
        r#"["k\u0065y"]"#,
        r#"["key"] + $bag"#,
        "[$coins]",
        "[[]]",
    ] {
        assert!(with(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn choice_reset_clears_inventory_and_replays_without_changing_history() -> Result<()> {
    let input = SOURCE
        .replace("$bag to []", "$bag to [\"rope\", \"Compass_2\"]")
        .replace("<<run $bag.delete(\"key\")>>", "<<set $bag to []>>")
        .replace(
            "$bag.includes(\"key\") and $coins >= 2",
            "$bag.includes(\"key\") and $coins >= 2 and $bag.length >= 3",
        );
    assert_ne!(input, SOURCE);
    let story = TwineSource::parse(&input)?.sugarcube()?;
    let routes = story.routes("Gate");
    let unlock = routes.iter().find(|route| route.label == "Unlock").unwrap();
    assert_eq!(unlock.effects, ["$bag = []"]);
    let mut player = story.player();
    let choose = |player: &mut qt_novel::sugarcube::Player<'_>, label: &str| -> Result<()> {
        let index = player
            .page()
            .choices
            .iter()
            .position(|c| c == label)
            .unwrap();
        player.choose(index)
    };
    choose(&mut player, "Search the wreck")?;
    assert!(!player.page().choices.iter().any(|c| c == "Unlock"));
    choose(&mut player, "Circle the harbour")?;
    let before = player.save();
    assert_eq!(
        player.page().variables["bag"],
        json!(["rope", "Compass_2", "key"])
    );
    choose(&mut player, "Unlock")?;
    assert_eq!(player.page().variables["bag"], json!([]));
    let after = player.save();
    assert_eq!(story.resume(&after)?.page().variables["bag"], json!([]));
    assert!(player.back());
    assert_eq!(
        player.page().variables["bag"],
        json!(["rope", "Compass_2", "key"])
    );
    assert_eq!(
        story.resume(&before)?.page().variables["bag"],
        json!(["rope", "Compass_2", "key"])
    );
    assert!(player.page().choices.iter().any(|c| c == "Unlock"));
    Ok(())
}

#[test]
fn inventory_replacement_rejects_invalid_assignments() -> Result<()> {
    let original = "<<run $bag.delete(\"key\")>>";
    for invalid in [
        "<<set $bag to [\"key\", \"key\"]>>",
        "<<set $bag to [] + $bag>>",
        "<<set $bag to [$coins]>>",
        "<<set $missing to []>>",
        "<<set $coins to []>>",
        "<<set $bag to false>>",
    ] {
        let input = SOURCE.replace(original, invalid);
        assert_ne!(input, SOURCE);
        assert!(
            TwineSource::parse(&input)?.sugarcube().is_err(),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn inventory_count_guard_tracks_test_state_and_back() -> Result<()> {
    let source = TwineSource::parse(COUNT_SOURCE)?;
    let story = source.sugarcube()?;
    let mut values = story.player().page().variables;
    values.insert("coins".into(), json!(2));
    let empty = story.test_from("Gate", &values)?;
    assert!(!empty.player().page().choices.iter().any(|c| c == "Unlock"));
    assert!(words(&empty.player().page().prose).contains("Bag count: 0"));
    values.insert("bag".into(), json!(["key"]));
    let filled = source.sugarcube()?.test_from("Gate", &values)?;
    let mut player = filled.player();
    assert!(words(&player.page().prose).contains("Bag count: 1"));
    let unlock = player
        .page()
        .choices
        .iter()
        .position(|c| c == "Unlock")
        .unwrap();
    player.choose(unlock)?;
    assert!(words(&player.page().prose).contains("Bag count: 0"));
    assert!(player.back());
    assert!(words(&player.page().prose).contains("Bag count: 1"));
    Ok(())
}

#[test]
fn inventory_test_state_and_checkpoint_are_separate() -> Result<()> {
    let source = TwineSource::parse(SOURCE)?;
    let story = source.sugarcube()?;
    let mut values = story.player().page().variables;
    values.insert("bag".into(), json!(["key"]));
    values.insert("coins".into(), json!(2));
    let test = source.sugarcube()?.test_from("Gate", &values)?;
    let mut player = test.player();
    assert_eq!(player.page().choices[0], "Unlock");
    let saved = player.save();
    assert!(story.resume(&saved).is_err());
    player.choose(0)?;
    assert_eq!(player.page().variables["bag"], json!([]));
    assert!(player.back());
    assert_eq!(player.page().variables["bag"], json!(["key"]));
    assert_eq!(test.resume(&saved)?.page().variables["coins"], 2);
    assert_eq!(story.player().page().variables["bag"], json!([]));
    Ok(())
}

#[test]
fn unsafe_or_undeclared_collection_operations_are_refused() -> Result<()> {
    for invalid in [
        SOURCE.replace("$bag.pushUnique(\"key\")", "$bag.pushUnique($coins)"),
        SOURCE.replace("$bag.includes(\"key\")", "$missing.includes(\"key\")"),
        SOURCE.replace("$bag.delete(\"key\")", "$bag.pop()"),
        SOURCE.replace("$bag to []", "$bag to [\"key\", 1]"),
    ] {
        assert!(TwineSource::parse(&invalid)?.sugarcube().is_err());
    }
    let story = TwineSource::parse(SOURCE)?.sugarcube()?;
    let mut player = story.player();
    assert!(player.choose(usize::MAX).is_err());
    assert!(!player.back());
    Ok(())
}
