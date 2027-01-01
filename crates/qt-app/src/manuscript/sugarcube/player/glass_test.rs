use super::*;
use anyhow::{Context, Result};
use qt_novel::TwineSource;
use std::path::Path;

#[test]
#[ignore = "requires a sandboxed Chrome or Chromium installation"]
fn glass_observatory_replays_controls_reveals_and_computed_destination() -> Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../qt-novel/tests/fixtures/harlowe-compatibility.twee")
        .canonicalize()?;
    let story = TwineSource::open(&path)?;
    let review = story.review_harlowe(&path, &std::collections::BTreeMap::new())?;
    let html =
        story.harlowe_player_html(&path, &std::collections::BTreeMap::new(), &review, None)?;
    let mut game = Game::new(html, 480, true)?;

    let entry = game.frame()?;
    assert!(entry.errors.is_empty(), "entry errors: {:?}", entry.errors);
    assert_eq!(entry.page.passage, "Entry");
    assert!(entry.page.prose.contains("brass door"));
    assert!(!entry.page.prose.contains("Night shift"));
    game.browser.eval(
        r#"(() => {
        const hidden = document.createElement('div');
        hidden.style.opacity = '0';
        hidden.innerHTML = '<span>private clue</span><button>secret choice</button>';
        document.querySelector('tw-passage').append(hidden);
        return true;
    })()"#,
    )?;
    let filtered = game.frame()?;
    assert!(!filtered.page.prose.contains("private clue"));
    assert_eq!(filtered.page.choices, entry.page.choices);

    game.step(Action::Choice(1))?;
    std::thread::sleep(Duration::from_millis(300));
    let locked = game.frame()?;
    assert!(locked.page.prose.contains("Night report locked."));
    assert!(!locked.page.prose.contains("Wind rising"));
    game.step(Action::Choice(0))?;
    let reveal = game.frame()?;
    assert!(reveal.page.prose.contains("Wind rising"));
    game.step(Action::Choice(
        reveal
            .page
            .choices
            .iter()
            .position(|s| s == "Return to the door")
            .context("return")?,
    ))?;
    let _ = game.frame()?;
    // The checkbox is choice/control 0; text and select controls have their
    // own indices and do not consume the passage-link indices.
    game.step(Action::Choice(0))?;
    game.step(Action::Text(0, "Selene".into()))?;
    game.step(Action::Select(1, 1))?;
    game.step(Action::Choice(1))?;
    std::thread::sleep(Duration::from_millis(300));
    let desk = game.frame()?;
    assert!(desk.errors.is_empty(), "desk errors: {:?}", desk.errors);
    assert_eq!(desk.page.passage, "Desk");
    assert!(desk.page.prose.contains("Doubled reading: 14"));
    assert!(desk.page.prose.contains("telescope bell rings"));

    game.step(Action::Choice(
        desk.page
            .choices
            .iter()
            .position(|choice| choice == "Follow the night report")
            .context("missing timed/storylet reveal")?,
    ))?;
    let report = game.frame()?;
    assert!(
        report.errors.is_empty(),
        "report errors: {:?}",
        report.errors
    );
    assert_eq!(report.page.passage, "Night report");
    assert!(report.page.prose.contains("green comet"));

    game.step(Action::Choice(
        report
            .page
            .choices
            .iter()
            .position(|choice| choice == "Go to the assigned station")
            .context("missing computed destination")?,
    ))?;
    let dome = game.frame()?;
    assert!(dome.errors.is_empty(), "dome errors: {:?}", dome.errors);
    assert_eq!(dome.page.passage, "Dome");
    assert!(dome.page.prose.contains("clears the rim"));
    let test = story.harlowe_player_html(&path, &BTreeMap::new(), &review, Some("Desk"))?;
    let mut test = Game::new(test, 480, true)?;
    let desk = test.frame()?;
    assert_eq!(desk.page.passage, "Desk");
    assert!(
        desk.temporary.iter().any(|[_, name, _]| name == "bright"),
        "{:?}",
        desk.temporary
    );
    assert!(!desk.page.prose.contains("_bright"));
    Ok(())
}

#[test]
#[ignore = "requires a sandboxed Chrome or Chromium installation"]
fn native_prompt_and_keyboard_in_private_player() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("dialog.twee");
    let fixture = include_str!("../../../../../qt-novel/tests/fixtures/harlowe-roundtrip.twee");
    std::fs::write(
        &path,
        fixture.replace(
            "The harbour is quiet.",
            r#"(set: $name to (prompt: "Enter a name", "Guest"))Welcome $name."#,
        ),
    )?;
    let story = TwineSource::open(&path)?;
    let edits = BTreeMap::new();
    let review = story.review_harlowe(&path, &edits)?;
    let mut game = Game::new(
        story.harlowe_player_html(&path, &edits, &review, None)?,
        480,
        true,
    )?;
    let start = game.frame()?;
    assert!(
        start.page.prose.contains("Enter a name"),
        "{} {:?}",
        start.page.prose,
        start.errors
    );
    assert_eq!(start.fields.len(), 1);
    game.step(Action::Text(0, "Zoë".into()))?;
    game.step(Action::Key("Enter", 13))?;
    let welcome = game.frame()?;
    assert!(
        welcome.page.prose.contains("Welcome Zoë"),
        "{}",
        welcome.page.prose
    );
    assert_eq!(
        game.browser.eval("window.open('about:blank') === null")?,
        true
    );
    Ok(())
}
