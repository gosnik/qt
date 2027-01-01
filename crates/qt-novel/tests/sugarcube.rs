use anyhow::Result;
use qt_novel::TwineSource;
use serde_json::Value;

const ORIGINAL: &str = include_str!("fixtures/sugarcube-original.json");
const SOURCES: &[&str] = &[
    include_str!("fixtures/sugarcube-roundtrip.twee"),
    include_str!("fixtures/sugarcube-returned.twee"),
    include_str!("fixtures/sugarcube-storydata.html"),
];

fn whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trace(input: &str, expected: &str) -> Result<()> {
    let source = TwineSource::parse(input)?;
    let story = source.sugarcube()?;
    let expected: Value = serde_json::from_str(expected)?;
    let mut player = story.player();
    let mut saved = String::new();
    for (i, visit) in expected["trace"].as_array().unwrap().iter().enumerate() {
        let action = visit["action"].as_str().unwrap();
        match action {
            "Start" => {}
            "Back" => assert!(player.back()),
            "Resume" => player = story.resume(&saved)?,
            "Restart" => player = story.player(),
            label => {
                if label == "Unlock" {
                    saved = player.save();
                }
                let page = player.page();
                let index = page
                    .choices
                    .iter()
                    .position(|c| c == label)
                    .unwrap_or_else(|| panic!("missing {label} at visit {i}"));
                player.choose(index)?;
            }
        }
        let page = player.page();
        assert_eq!(
            page.passage,
            visit["passage"].as_str().unwrap(),
            "visit {i}"
        );
        assert_eq!(
            whitespace(&page.prose),
            whitespace(visit["prose"].as_str().unwrap()),
            "visit {i}"
        );
        let choices: Vec<String> = serde_json::from_value(visit["choices"].clone())?;
        assert_eq!(page.choices, choices, "visit {i}");
        assert_eq!(page.choices.is_empty(), visit["ending"], "ending {i}");
        assert_eq!(page.variables.get("key"), Some(&visit["key"]), "visit {i}");
        assert_eq!(
            page.variables.get("coins"),
            Some(&visit["coins"]),
            "visit {i}"
        );
    }
    Ok(())
}

#[test]
fn fixtures_match_original_twelve_visit_trace() -> Result<()> {
    for source in SOURCES {
        trace(source, ORIGINAL)?;
    }
    if let Some(path) = std::env::var_os("QT_TWINE_REFERENCE_HTML") {
        trace(&std::fs::read_to_string(path)?, ORIGINAL)?;
    }
    Ok(())
}

#[test]
fn rejects_invalid_clicks_and_unsupported_state_operations() -> Result<()> {
    let input = SOURCES[0];
    let story = TwineSource::parse(input)?.sugarcube()?;
    let mut player = story.player();
    assert!(player.choose(usize::MAX).is_err());
    assert!(!player.back());
    let missing = input.replace("<<set $coins to 0>>", "");
    let unsupported = input.replace("<<if $key and $coins >= 2>>", "<<if $key and evil()>>");
    let effect = input.replace("<<set $key to true>>", "<<set $key to evil()>>");
    for invalid in [missing, unsupported, effect] {
        let parsed = TwineSource::parse(&invalid)?;
        assert!(parsed.sugarcube().is_err());
    }
    Ok(())
}

#[test]
fn state_changes_are_atomic_and_saves_are_source_bound() -> Result<()> {
    let input = SOURCES[0];
    let story = TwineSource::parse(input)?.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    let saved = player.save();
    let edited = TwineSource::parse(&input.replace(">= 2", ">= 3"))?.sugarcube()?;
    assert!(edited.resume(&saved).is_err());
    let commented = input.replace("[[Walk past->Gate]]", "/% [[Walk past->Gate]] %/");
    assert!(TwineSource::parse(&commented)?.sugarcube().is_err());
    let overflow =
        TwineSource::parse(&input.replace("coins to 0", "coins to 2147483647"))?.sugarcube()?;
    let mut blocked = overflow.player();
    let before = blocked.page();
    assert!(blocked.choose(0).is_err());
    assert_eq!(blocked.page().variables, before.variables);
    assert!(!blocked.back());
    Ok(())
}

#[test]
fn edited_story_matches_stock_twine_before_and_after_return() -> Result<()> {
    use sha2::{Digest, Sha256};
    let expected = include_str!("fixtures/sugarcube-edited.json");
    let reference: Value = serde_json::from_str(expected)?;
    let exported = SOURCES[0]
        .replace("weighs down your pocket", "gleams in the café light")
        .replace(">= 2", ">= 3");
    assert_eq!(
        reference["sha256"],
        format!("{:x}", Sha256::digest(exported.as_bytes()))
    );
    trace(&exported, expected)?;
    let before = TwineSource::parse(&exported)?;
    let verify = |text: &str| -> Result<()> {
        trace(text, expected)?;
        let after = TwineSource::parse(text)?;
        assert_eq!(before.title(), after.title());
        for key in [
            "ifid",
            "format",
            "format-version",
            "start",
            "zoom",
            "tag-colors",
        ] {
            assert_eq!(before.metadata()[key], after.metadata()[key]);
        }
        assert_eq!(before.passages().len(), after.passages().len());
        for p in before.passages() {
            let q = after.passages().iter().find(|q| q.id == p.id).unwrap();
            assert_eq!(p.body, q.body);
            assert_eq!(p.tags, q.tags);
            for key in ["position", "size"] {
                if !p.metadata[key].is_null() {
                    assert_eq!(p.metadata[key], q.metadata[key]);
                }
            }
        }
        Ok(())
    };
    verify(include_str!("fixtures/sugarcube-edited-returned.twee"))?;
    if let Some(path) = std::env::var_os("QT_TWINE_EDITED_DIR") {
        let dir = std::path::PathBuf::from(path);
        for name in ["published.html", "returned.twee"] {
            let text = std::fs::read_to_string(dir.join(name))?;
            assert!(!text.contains("PRIVATE_LANTERN_80_"));
            verify(&text)?;
        }
    }
    Ok(())
}

#[test]
fn disposable_arrivals_keep_checkpoints_separate_and_inspect_hidden_routes() -> Result<()> {
    let source = TwineSource::parse(SOURCES[0])?;
    let original = source.sugarcube()?;
    let mut vars = original.player().page().variables;
    let no_key = source.sugarcube()?.test_from("Gate", &vars)?;
    let first = no_key.player();
    let routes = first.inspect_routes();
    assert_eq!(routes[0].0.label, "Unlock");
    assert!(!routes[0].1);
    assert_eq!(routes[0].0.effects, ["$key = false"]);
    let save = first.save();
    assert!(original.resume(&save).is_err());
    assert!(
        source
            .sugarcube()?
            .test_from("Quay", &vars)?
            .resume(&save)
            .is_err()
    );
    vars.insert("coins".into(), 2.into());
    vars.insert("key".into(), true.into());
    let keyed = source.sugarcube()?.test_from("Gate", &vars)?;
    assert!(keyed.resume(&save).is_err());
    let mut player = keyed.player();
    assert!(player.inspect_routes()[0].1);
    player.choose(0)?;
    assert_eq!(player.page().passage, "Open");
    assert_eq!(player.page().variables["key"], false);
    assert_eq!(keyed.resume(&player.save())?.page().passage, "Open");
    assert!(player.back());
    assert_eq!(player.page().variables, vars);
    assert_eq!(original.player().page().passage, "Quay");
    assert_eq!(source.original(), SOURCES[0]);
    assert!(source.sugarcube()?.test_from("StoryInit", &vars).is_err());
    for invalid in [
        serde_json::json!(3.5),
        serde_json::json!(2147483648_i64),
        true.into(),
    ] {
        vars.insert("coins".into(), invalid);
        assert!(source.sugarcube()?.test_from("Gate", &vars).is_err());
    }
    vars.insert("coins".into(), 0.into());
    vars.insert("unknown".into(), true.into());
    assert!(source.sugarcube()?.test_from("Gate", &vars).is_err());
    Ok(())
}

#[test]
fn issue_review_collects_passage_blockers_without_mutating_or_relaxing_preview() -> Result<()> {
    use std::{collections::BTreeMap, fs};
    for input in [SOURCES[0], SOURCES[2]] {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("source");
        fs::write(&path, input)?;
        let source = TwineSource::open(&path)?;
        let body = |name: &str| {
            source
                .passages()
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .body
                .clone()
        };
        let mut edits = BTreeMap::from([
            (
                "Quay".into(),
                body("Quay").replace("<<set $key to true>>", "<<set $key to evil()>>"),
            ),
            (
                "Gate".into(),
                body("Gate").replace("<<if $key and $coins >= 2>>", "<<if evil()>>"),
            ),
            ("Open".into(), format!("{} <<run evil()>>", body("Open"))),
        ]);
        let issues = source.sugarcube_issues(&edits)?;
        for name in ["Quay", "Gate", "Open"] {
            assert!(
                issues
                    .iter()
                    .any(|i| i.passage.as_deref() == Some(name) && !i.message.is_empty()),
                "{name}: {issues:?}"
            );
        }
        assert!(source.sugarcube().is_ok());
        assert!(source.edited_twee(&edits).is_err());
        let destination = tmp.path().join("out.html");
        assert!(
            source
                .export_sugarcube_html(&path, &destination, &edits)
                .is_err()
        );
        assert!(!destination.exists());
        edits.insert("Quay".into(), body("Quay"));
        let remaining = source.sugarcube_issues(&edits)?;
        assert!(
            !remaining
                .iter()
                .any(|i| i.passage.as_deref() == Some("Quay"))
        );
        assert!(
            remaining
                .iter()
                .any(|i| i.passage.as_deref() == Some("Gate"))
        );
        edits.insert("Gate".into(), body("Gate"));
        edits.insert("Open".into(), body("Open"));
        assert!(source.sugarcube_issues(&edits)?.is_empty());
        assert!(source.edited_twee(&edits)?.sugarcube().is_ok());
        assert_eq!(fs::read_to_string(&path)?, input);
        assert_eq!(source.original(), input);
    }
    Ok(())
}

#[test]
fn story_script_blocker_does_not_hide_passage_issues() -> Result<()> {
    use std::collections::BTreeMap;
    let html = SOURCES[2].replace(
        r#"<script role="script" id="twine-user-script" type="text/twine-javascript"></script>"#,
        r#"<script role="script" id="twine-user-script" type="text/twine-javascript">evil()</script>"#,
    );
    let source = TwineSource::parse(&html)?;
    let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
    let edits = BTreeMap::from([("Quay".into(), format!("{} <<run evil()>>", quay.body))]);
    let issues = source.sugarcube_issues(&edits)?;
    assert!(
        issues
            .iter()
            .any(|i| i.passage.is_none() && i.message.contains("script"))
    );
    assert!(issues.iter().any(|i| i.passage.as_deref() == Some("Quay")));
    assert!(source.sugarcube().is_err());
    assert!(source.edited_twee(&BTreeMap::new()).is_err());
    assert!(
        source
            .sugarcube_issues(&BTreeMap::new())?
            .iter()
            .any(|i| i.passage.is_none())
    );
    Ok(())
}

#[test]
fn failed_initializer_does_not_supply_partial_state_to_review() -> Result<()> {
    let source = TwineSource::parse(SOURCES[0])?;
    let edits = std::collections::BTreeMap::from([
        (
            "StoryInit".into(),
            "<<set $coins to 1>><<run unknown()>>".into(),
        ),
        ("Open".into(), "<<print $coins>>".into()),
    ]);
    let issues = source.sugarcube_issues(&edits)?;
    for name in ["StoryInit", "Open"] {
        assert!(
            issues.iter().any(|i| i.passage.as_deref() == Some(name)),
            "{issues:?}"
        );
    }
    Ok(())
}

#[test]
fn issue_spans_locate_independent_blockers_in_edited_bodies() -> Result<()> {
    use std::{collections::BTreeMap, fs};
    for input in [SOURCES[0], SOURCES[2]] {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("source");
        fs::write(&path, input)?;
        let source = TwineSource::open(&path)?;
        let body = "🌊 Café\r\n[[Same->Missing A]]\r\n[[Same->Missing B]]\r\n\
<<link \"Bad setter\" \"Gate\">><<set $key to evil()>><</link>>\r\n\
<<link \"Good setter\" \"Gate\">><<set $key to true>><</link>>\r\n\
<<if evil()>>[[First->Gate]]<<else>>[[Second->Open]]<</if>>\r\n[[Independent->Closed]]";
        let edits = BTreeMap::from([("Open".into(), body.into())]);
        let issues = source.sugarcube_issues(&edits)?;
        let spans: Vec<&str> = issues
            .iter()
            .filter(|i| i.passage.as_deref() == Some("Open"))
            .filter_map(|i| i.span.clone())
            .map(|span| &body[span])
            .collect();
        for token in [
            "[[Same->Missing A]]",
            "[[Same->Missing B]]",
            "<<set $key to evil()>>",
            "<<if evil()>>",
            "[[First->Gate]]",
            "[[Second->Open]]",
        ] {
            assert!(spans.contains(&token), "missing {token:?} in {spans:?}");
        }
        let repeated: Vec<_> = issues
            .iter()
            .filter(|i| i.choice.as_deref() == Some("Same"))
            .collect();
        assert_eq!(repeated.len(), 2);
        assert_ne!(repeated[0].span, repeated[1].span);
        assert_eq!((repeated[0].line, repeated[1].line), (Some(2), Some(3)));
        for choice in ["First", "Second"] {
            assert!(issues.iter().any(|i| i.choice.as_deref() == Some(choice) && i.message.contains("condition")));
        }
        assert!(
            !spans
                .iter()
                .any(|s| s.contains("Independent") || s.contains("Good setter"))
        );
        assert!(source.edited_twee(&edits).is_err());
        let output = tmp.path().join("out.html");
        assert!(
            source
                .export_sugarcube_html(&path, &output, &edits)
                .is_err()
        );
        assert!(!output.exists());
        assert_eq!(fs::read_to_string(&path)?, input);
        let original = source
            .passages()
            .iter()
            .find(|p| p.name == "Open")
            .unwrap()
            .body
            .clone();
        let fixed = BTreeMap::from([("Open".into(), original)]);
        assert!(source.sugarcube_issues(&fixed)?.is_empty());
        assert!(source.edited_twee(&fixed)?.sugarcube().is_ok());
    }
    Ok(())
}

#[test]
fn issue_details_are_bounded_with_truncation_notice() -> Result<()> {
    use std::collections::BTreeMap;
    for input in [SOURCES[0], SOURCES[2]] {
        let source = TwineSource::parse(input)?;
        let body = (0..600)
            .map(|i| format!("[[Same->Missing {i}]]\n"))
            .collect::<String>();
        let edits = BTreeMap::from([("Open".into(), body)]);
        let issues = source.sugarcube_issues(&edits)?;
        assert!(issues.len() <= 513, "{}", issues.len());
        assert!(
            issues
                .iter()
                .any(|i| i.message.to_lowercase().contains("limit")
                    || i.message.to_lowercase().contains("truncat"))
        );
        assert!(source.edited_twee(&edits).is_err());
    }
    Ok(())
}

#[test]
fn conditional_branches_match_stock_play_and_twine_return() -> Result<()> {
    let reference = include_str!("fixtures/sugarcube-branches.json");
    trace(include_str!("fixtures/sugarcube-branches.twee"), reference)?;
    trace(
        include_str!("fixtures/sugarcube-branches-returned.twee"),
        reference,
    )?;
    if let Some(path) = std::env::var_os("QT_TWINE_BRANCHES_HTML") {
        trace(&std::fs::read_to_string(path)?, reference)?;
    }
    Ok(())
}

#[test]
fn ordered_branches_keep_hidden_route_conditions_and_edit_locations() -> Result<()> {
    use qt_novel::{
        PassageEdit,
        sugarcube::{Comparison, StateValue},
    };
    use std::collections::BTreeMap;
    let gate = r#"<<if not $key>>[[No key->Closed]]<<elseif $coins lt 2>>[[Wait->Gate]]<<elseif $coins gt 0>>[[Enter->Open]]<<else>>[[Leave->Closed]]<</if>>"#;
    let input=SOURCES[0].replace("<<if $key>>A brass key weighs down your pocket.<<else>>Your pocket holds only a scrap of rope.<</if>>",gate);
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("story.twee");
    std::fs::write(&path, &input)?;
    let source = TwineSource::open(&path)?;
    let story = source.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    let routes = player.inspect_routes();
    assert_eq!(
        routes[..4]
            .iter()
            .map(|(_, visible)| *visible)
            .collect::<Vec<_>>(),
        [false, true, false, false]
    );
    assert_eq!(
        routes[2]
            .0
            .conditions
            .iter()
            .map(|s| s.as_ref())
            .collect::<Vec<_>>(),
        ["not (not $key)", "not ($coins lt 2)", "$coins gt 0"]
    );
    let edits = BTreeMap::new();
    let form = source.state_form("Gate", &edits)?;
    let mut values: Vec<_> = form
        .fields()
        .iter()
        .map(|field| field.value.clone())
        .collect();
    assert_eq!(values[0], StateValue::Forbids("key".into()));
    values[1] = StateValue::Compare("coins".into(), Comparison::Less, 1);
    let changed = form.apply(&source, &path, &edits, &values)?;
    assert_eq!(
        source.edited_twee(&changed)?.original(),
        input.replace("lt 2", "lt 1")
    );
    let (source, changed) = source.arrange(
        &changed,
        PassageEdit::Rename {
            from: "Open".into(),
            to: "Inside".into(),
        },
    )?;
    let story = source.edited_twee(&changed)?.sugarcube()?;
    let mut player = story.player();
    player.choose(0)?;
    assert_eq!(player.page().choices[0], "Enter");
    player.choose(0)?;
    assert_eq!(player.page().passage, "Inside");
    Ok(())
}

#[test]
fn invalid_elseif_reports_the_macro_and_never_enables_a_fallback() -> Result<()> {
    let original = include_str!("fixtures/sugarcube-branches.twee");
    for expr in [
        "$missing",
        "not $coins",
        "$key or",
        "$coins is 010",
        "$coins lt false",
        "$coins lt 2147483648",
        "$key and run()",
    ] {
        let bad = format!("<<elseif {expr}>>");
        let input = original.replace("<<elseif $coins is 1>>", &bad);
        let source = TwineSource::parse(&input)?;
        let gate = source.passages().iter().find(|p| p.name == "Gate").unwrap();
        let issues = source.sugarcube_issues(&Default::default())?;
        assert!(
            issues.iter().any(|issue| issue
                .span
                .as_ref()
                .is_some_and(|range| gate.body.get(range.clone()) == Some(&bad))),
            "{expr}"
        );
        assert!(source.sugarcube().is_err());
    }
    for invalid in [
        "<<else>><<elseif $key>>".to_owned(),
        "<<elseif $key>>".repeat(32),
    ] {
        let input = original.replace("<<elseif $coins is 1>>", &invalid);
        assert!(TwineSource::parse(&input)?.sugarcube().is_err());
    }
    Ok(())
}

const SHARED: &str = include_str!("fixtures/sugarcube-includes.twee");

#[test]
fn shared_passages_match_stock_and_keep_their_source_on_rename() -> Result<()> {
    let expected = include_str!("fixtures/sugarcube-branches.json");
    trace(SHARED, expected)?;
    trace(
        include_str!("fixtures/sugarcube-includes-returned.twee"),
        expected,
    )?;
    if let Some(path) = std::env::var_os("QT_TWINE_INCLUDES_HTML") {
        trace(&std::fs::read_to_string(path)?, expected)?;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sugarcube-includes.twee");
    let source = TwineSource::open(&path)?;
    let html = source.sugarcube_player_html(&path, &Default::default(), None)?;
    trace(&html, expected)?;
    if let Some(dest) = std::env::var_os("QT_TWINE_INCLUDES_EXPORT") {
        source.export_sugarcube_html(&path, std::path::Path::new(&dest), &Default::default())?;
    }
    let (source, edits) = source.arrange(
        &Default::default(),
        qt_novel::PassageEdit::Rename {
            from: "Gate choices".into(),
            to: "Harbour routes".into(),
        },
    )?;
    let draft = source.edited_twee(&edits)?;
    assert!(draft.original().contains(r#"<<include "Harbour routes">>"#));
    assert!(!draft.original().contains("Gate choices"));
    trace(draft.original(), expected)
}

#[test]
fn repeated_includes_distinguish_live_and_hidden_occurrences() -> Result<()> {
    let shared = r#"<<include "Gate choices">>"#;
    let input = SHARED.replace(
        shared,
        &format!("<<if $key>>{shared}<<else>>{shared}<</if>>"),
    );
    let story = TwineSource::parse(&input)?.sugarcube()?;
    for (index, expected) in [
        (0, [false, true, true, false, false, false]),
        (1, [false, false, false, false, true, true]),
    ] {
        let mut player = story.player();
        player.choose(index)?;
        let routes = player.inspect_routes();
        assert_eq!(routes.iter().map(|(_, v)| *v).collect::<Vec<_>>(), expected);
        assert_eq!(routes[3].0.conditions[0].as_ref(), "not ($key)");
        assert_eq!(player.page().choices, ["Circle the harbour", "Leave"]);
        player.choose(0)?;
        assert_eq!(player.page().variables["coins"], 2 - index);
    }
    Ok(())
}

#[test]
fn unsafe_includes_block_review_playback_and_export_even_when_hidden() -> Result<()> {
    let needle = r#"<<include "Gate choices">>"#;
    for invalid in [
        r#"<<include "Missing">>"#,
        r#"<<include "StoryInit">>"#,
        "<<include $key>>",
        r#"<<include "Gate">>"#,
        r#"<<include "Gate detail">>"#,
        r#"<<include "Gate choices" "div">>"#,
    ] {
        let input = SHARED.replace(needle, &format!("<<if $key>>{invalid}<</if>>"));
        let source = TwineSource::parse(&input)?;
        assert!(source.sugarcube().is_err());
        assert!(!source.sugarcube_issues(&Default::default())?.is_empty());
        assert!(source.edited_twee(&Default::default()).is_err());
    }
    // A small number of syntactic items can still replay a large body.
    let input = SHARED.replace(needle, &r#"<<include "Large">>"#.repeat(300))
        + "\n:: Large\n"
        + &"x".repeat(60_000);
    let source = TwineSource::parse(&input)?;
    assert!(
        source
            .sugarcube_issues(&Default::default())?
            .iter()
            .any(|i| i.message.contains("16 MiB"))
    );
    assert!(source.sugarcube().is_err());
    for (depth, copies, reason) in [(9, 1, "depth"), (6, 6, "item limit")] {
        let mut input = SHARED.replace(needle, r#"<<include "Nested0">>"#);
        for i in 0..depth {
            let body = format!(r#"<<include "Nested{}">>"#, i + 1).repeat(copies);
            input.push_str(&format!("\n:: Nested{i}\n{body}\n"));
        }
        input.push_str(&format!("\n:: Nested{depth}\nEnd\n"));
        let source = TwineSource::parse(&input)?;
        assert!(
            source
                .sugarcube_issues(&Default::default())?
                .iter()
                .any(|i| i.message.contains(reason))
        );
        assert!(source.sugarcube().is_err());
    }
    Ok(())
}
