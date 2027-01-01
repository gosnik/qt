use anyhow::Result;
use qt_novel::{PassageEdit, TwineFormat, TwineSource, sugarcube::StateValue};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

const SOURCE: &str = include_str!("fixtures/sugarcube-init.twee");
const REFERENCE: &str = include_str!("fixtures/sugarcube-init.json");

fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trace(input: &str) -> Result<()> {
    let story = TwineSource::parse(input)?.sugarcube()?;
    let reference: Value = serde_json::from_str(REFERENCE)?;
    let mut player = story.player();
    let mut checkpoint = String::new();
    for (i, visit) in reference["trace"].as_array().unwrap().iter().enumerate() {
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
                    .unwrap_or_else(|| panic!("missing {label} at {i}"));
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
        assert_eq!(page.variables["key"], visit["key"], "visit {i}");
        assert_eq!(page.variables["coins"], visit["coins"], "visit {i}");
    }
    Ok(())
}

#[test]
fn startup_matches_stock_and_export() -> Result<()> {
    trace(SOURCE)?;
    if let Some(path) = std::env::var_os("QT_TWINE_INIT_HTML") {
        let path = std::path::PathBuf::from(path);
        trace(&fs::read_to_string(&path)?)?;
        trace(&fs::read_to_string(path.with_file_name("returned.twee"))?)?;
    }
    if let Some(path) = std::env::var_os("QT_TWINE_INIT_EXPORT") {
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("story.twee");
        fs::write(&input, SOURCE)?;
        TwineSource::open(&input)?.export_sugarcube_html(
            &input,
            Path::new(&path),
            &BTreeMap::new(),
        )?;
        trace(&fs::read_to_string(path)?)?;
    }
    Ok(())
}

#[test]
fn startup_controls_are_typed_and_source_bound() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("story.twee");
    fs::write(&path, SOURCE)?;
    let source = TwineSource::open(&path)?;
    let keys = source.passages().iter().find(|p| p.name == "Keys").unwrap();
    assert!(keys.is_initialization_for(TwineFormat::SugarCube2373));
    assert!(!keys.is_playable_for(TwineFormat::SugarCube2373));
    assert!(keys.is_playable_for(TwineFormat::Harlowe339));
    let edits = BTreeMap::new();
    let form = source.state_form("Keys", &edits)?;
    assert_eq!(form.fields().len(), 1);
    assert!(matches!(form.fields()[0].value, StateValue::Flag(false)));
    let updated = form.apply(&source, &path, &edits, &[StateValue::Flag(true)])?;
    assert!(updated["Keys"].starts_with("<<set $key to true>>"));
    let changed = source.edited_twee(&updated)?;
    assert_eq!(changed.sugarcube()?.player().page().variables["key"], true);
    let edited_html = tmp.path().join("edited.html");
    source.export_sugarcube_html(&path, &edited_html, &updated)?;
    let reopened = TwineSource::open(&edited_html)?;
    assert_eq!(reopened.sugarcube()?.player().page().variables["key"], true);
    assert!(
        changed
            .sugarcube()?
            .test_from("Keys", &changed.sugarcube()?.player().page().variables)
            .is_err()
    );
    assert!(
        source
            .arrange(&edits, PassageEdit::Start("Keys".into()))
            .is_err()
    );
    assert!(
        source
            .arrange(
                &edits,
                PassageEdit::Connect {
                    from: "Quay".into(),
                    to: "Keys".into(),
                    label: "Keys".into(),
                }
            )
            .is_err()
    );
    for (before, after) in [
        (r#""start": "Quay""#, r#""start": "Keys""#),
        ("[[Walk past->Gate]]", "[[Walk past->Keys]]"),
        ("[[Walk past->Gate]]", r#"<<include "Keys">>"#),
        ("<<set $key to false>>", "<<set $coins to false>>"),
        ("<<set $key to false>>", "<<run evil()>>"),
        ("[init]", "[init script]"),
        ("[init]", "[init stylesheet]"),
        ("[init]", "[init init]"),
        (":: Keys [init]", ":: PassageHeader [init]"),
        (":: Keys [init]", ":: PassageReady [init]"),
        (":: Keys [init]", ":: MenuOptions [init]"),
    ] {
        let bad = SOURCE.replace(before, after);
        let parsed = TwineSource::parse(&bad)?;
        assert!(parsed.sugarcube().is_err(), "{after}");
        assert!(!parsed.sugarcube_issues(&edits)?.is_empty(), "{after}");
    }
    assert!(TwineSource::parse(&SOURCE.replace(":: Keys [init]", ":: StoryInit [init]")).is_err());
    fs::write(&path, "changed")?;
    assert!(
        form.apply(&source, &path, &edits, &[StateValue::Flag(true)])
            .is_err()
    );
    Ok(())
}

#[test]
fn removing_init_tag_validates_the_combined_body_and_reimports() -> Result<()> {
    let source = TwineSource::parse(SOURCE)?;
    let edits = BTreeMap::from([
        ("Keys".into(), "A note about the key.\n\n".into()),
        (
            "StoryInit".into(),
            "<<set $key to false>>\n<<set $coins to 0>>\n\n".into(),
        ),
    ]);
    let (base, retained) = source.arrange(
        &edits,
        PassageEdit::Tags {
            name: "Keys".into(),
            tags: vec![],
        },
    )?;
    let combined = base.edited_twee(&retained)?;
    assert!(
        combined
            .passages()
            .iter()
            .find(|p| p.name == "Keys")
            .unwrap()
            .is_playable_for(TwineFormat::SugarCube2373)
    );
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("incoming.twee");
    fs::write(&path, SOURCE)?;
    let incoming = TwineSource::open(&path)?;
    let review = base.reimport(incoming, &retained)?;
    let resolved = review.resolve(&path, &BTreeMap::new())?;
    base.edited_twee(&resolved)?;
    Ok(())
}
