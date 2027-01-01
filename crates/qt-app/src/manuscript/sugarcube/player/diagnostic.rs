//! Harlowe Test provides rendered expression text but no reliable offsets.
//! This is an exact search of the reviewed source, never an edit instruction.
use super::*;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub(super) struct Diagnostic {
    pub(super) message: String,
    pub(super) expression: String,
    pub(super) enclosing: String,
}

#[derive(Clone)]
pub(super) struct Lookup {
    passage: String,
    error: Diagnostic,
    enclosing: bool,
    chosen: Option<(String, usize)>,
}

pub(super) struct Options {
    request: Lookup,
    matches: Vec<Issue>,
}

impl Options {
    pub(super) fn ui(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.strong("Choose a source occurrence");
        ui.monospace(self.request.needle());
        ui.weak("These are exact text matches. Harlowe supplies no source offset.");
        egui::ScrollArea::vertical()
            .id_salt("error-matches")
            .max_height(160.)
            .show(ui, |ui| {
                for issue in &self.matches {
                    if let (Some(name), Some(line), Some(span)) =
                        (&issue.passage, issue.line, &issue.span)
                        && ui
                            .button(format!("{name} · line {line} · byte {}", span.start))
                            .clicked()
                    {
                        let mut request = self.request.clone();
                        request.chosen = Some((name.to_string(), span.start));
                        action = Some(Action::Locate(request));
                    }
                }
            });
        if self.matches.len() == 32 {
            ui.weak("Showing up to 32 matches.");
        }
        action
    }
}

impl Lookup {
    fn needle(&self) -> &str {
        if self.enclosing {
            &self.error.enclosing
        } else {
            &self.error.expression
        }
    }
    pub(super) fn resolve(self, frame: &mut Frame, draft: &Draft) {
        if self.passage == frame.page.passage && frame.errors.contains(&self.error) {
            let mut matches = occurrences(draft, self.needle());
            if let Some((name, start)) = &self.chosen {
                frame.source = matches.into_iter().find(|m| {
                    m.passage.as_deref() == Some(name)
                        && m.span.as_ref().is_some_and(|s| s.start == *start)
                });
            } else if matches.len() == 1 {
                frame.source = matches.pop();
            } else if !matches.is_empty() {
                frame.options = Some(Options {
                    request: self,
                    matches,
                });
            }
        }
        frame.lookup_failed = frame.options.is_none() && frame.source.is_none();
    }
}

impl Diagnostic {
    pub(super) fn lookup(&self, passage: &str, enclosing: bool) -> Lookup {
        Lookup {
            passage: passage.to_owned(),
            error: self.clone(),
            enclosing,
            chosen: None,
        }
    }
}

fn occurrences(draft: &Draft, needle: &str) -> Vec<Issue> {
    let mut matches = Vec::new();
    if needle.trim().is_empty() || needle.len() > 16384 {
        return matches;
    }
    for p in draft
        .source
        .passages()
        .iter()
        .filter(|p| !p.is_stylesheet() && !p.is_script())
    {
        let body = draft.edits.get(&p.name).unwrap_or(&p.body);
        let mut offset = 0;
        while let Some(relative) = body[offset..].find(needle) {
            let at = offset + relative;
            matches.push(Issue {
                passage: Some(p.name.as_str().into()),
                span: Some(at..at + needle.len()),
                line: Some(1 + body[..at].bytes().filter(|&b| b == b'\n').count()),
                choice: None,
                message: String::new(),
            });
            if matches.len() == 32 {
                return matches;
            }
            offset = at + needle.chars().next().map_or(1, char::len_utf8);
        }
    }
    matches
}

#[test]
#[ignore = "requires sandboxed Chromium"]
fn test_error_finds_unique_included_draft_expression() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("story.twee");
    let original = include_str!("../../../../../qt-novel/tests/fixtures/harlowe-roundtrip.twee");
    std::fs::write(&path, original)?;
    let source = Arc::new(TwineSource::open(&path)?);
    let expression = r#"(print: 2+"x")"#;
    let mut draft = Draft {
        source,
        path,
        edits: BTreeMap::from([
            ("Quay".to_owned(), r#"(display: "Closed")"#.into()),
            ("Closed".to_owned(), format!("Café 🌊\n{expression}")),
        ]),
        selected: 0,
        exported: None,
    };
    let review = draft.source.review_harlowe(&draft.path, &draft.edits)?;
    let html =
        draft
            .source
            .harlowe_player_html(&draft.path, &draft.edits, &review, Some("Quay"))?;
    let mut frame = Game::new(html, 420, true)?.frame()?;
    assert_eq!(frame.errors.len(), 1, "{:?}", frame.errors);
    let error = frame.errors[0].clone();
    assert_eq!(error.expression, expression);
    assert!(!frame.page.prose.contains(&error.message));
    error.lookup("Quay", false).resolve(&mut frame, &draft);
    let issue = frame.source.take().context("No unique source")?;
    assert_eq!(issue.passage.as_deref(), Some("Closed"));
    assert_eq!(issue.line, Some(2));
    assert_eq!(&draft.edits["Closed"][issue.span.unwrap()], expression);
    draft.edits.insert("Quay".into(), expression.into());
    error.lookup("Quay", false).resolve(&mut frame, &draft);
    assert!(frame.source.is_none());
    let candidates = frame.options.take().context("Expected ambiguous lookup")?;
    assert_eq!(candidates.matches.len(), 2);
    let mut request = candidates.request;
    request.chosen = Some(("Quay".into(), 0));
    request.clone().resolve(&mut frame, &draft);
    assert_eq!(
        frame.source.take().unwrap().passage.as_deref(),
        Some("Quay")
    );
    draft.edits.clear();
    request.resolve(&mut frame, &draft);
    assert!(frame.lookup_failed);
    let outer = r#"(print: "(print: " + "5/0)")"#;
    draft.edits.insert("Quay".into(), outer.into());
    let review = draft.source.review_harlowe(&draft.path, &draft.edits)?;
    let html =
        draft
            .source
            .harlowe_player_html(&draft.path, &draft.edits, &review, Some("Quay"))?;
    let mut frame = Game::new(html, 420, true)?.frame()?;
    let error = frame.errors[0].clone();
    assert_eq!(error.expression, "(print: 5/0)");
    assert_eq!(error.enclosing, outer);
    error.lookup("Quay", false).resolve(&mut frame, &draft);
    assert!(frame.lookup_failed);
    error.lookup("Quay", true).resolve(&mut frame, &draft);
    assert_eq!(frame.source.take().unwrap().span, Some(0..outer.len()));
    frame.errors.clear();
    error.lookup("Quay", true).resolve(&mut frame, &draft);
    assert!(frame.lookup_failed);
    assert_eq!(std::fs::read_to_string(draft.path)?, original);
    Ok(())
}
