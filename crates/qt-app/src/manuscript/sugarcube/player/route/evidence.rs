//! Author-confirmed text matches only. Rendered text cannot establish which
//! macro produced it. No observations enter the book ledger or a prompt.
use super::*;
use qt_novel::{TwineRouteEvidence, writer_profile::digest};

pub(super) struct Match {
    pub anchor: TwineRouteEvidence,
    passage: String,
    text: String,
}

impl Match {
    pub fn show(&self, ui: &mut egui::Ui) {
        let a = &self.anchor;
        ui.strong(format!(
            "Visit {} · state {} · {}",
            a.visit + 1,
            a.state + 1,
            self.passage
        ));
        ui.label(&self.text);
        ui.weak(format!(
            "Draft characters {}–{} · exact text match",
            a.span[0] + 1,
            a.span[1]
        ));
    }
}

pub(super) fn candidates(route: &Route, draft: &Draft) -> Vec<Match> {
    let mut matches = Vec::new();
    for (index, visit) in route.visits.iter().enumerate() {
        let mut passages = draft
            .source
            .passages()
            .iter()
            .filter(|p| p.name == visit.passage);
        let Some(passage) = passages.next() else {
            continue;
        };
        if passages.next().is_some() || passage.is_stylesheet() || passage.is_script() {
            continue;
        }
        let body = draft.edits.get(&passage.name).unwrap_or(&passage.body);
        collect(index, visit, body, &mut matches);
        if matches.len() >= 64 {
            break;
        }
    }
    matches
}

fn collect(index: usize, visit: &Visit, body: &str, out: &mut Vec<Match>) {
    // Bound repeated scans of author-controlled source and browser text.
    for (state, snapshot) in visit.snapshots.iter().enumerate() {
        for line in body.lines().take(64) {
            let line = line.trim();
            let length = line.chars().take(513).count();
            if !(8..=512).contains(&length)
                || line.contains(['<', '>', '[', ']', '(', ')', '`'])
                || line.chars().any(char::is_control)
            {
                continue;
            }
            let Some(at) = snapshot.prose.find(line) else {
                continue;
            };
            if snapshot.prose.rfind(line) != Some(at) {
                continue;
            }
            let Some(pos) = body.find(line) else { continue };
            if body.rfind(line) != Some(pos) {
                continue;
            }
            let start = body[..pos].chars().count();
            if start + length > 65_536 {
                continue;
            }
            out.push(Match {
                anchor: TwineRouteEvidence {
                    visit: index,
                    state,
                    span: [start, start + length],
                    passage: digest(&visit.passage),
                    quote: digest(line),
                },
                passage: visit.passage.clone(),
                text: line.into(),
            });
            if out.len() >= 64 {
                return;
            }
        }
    }
}

#[test]
fn exact_visible_match_keeps_reveal_and_unicode_offsets_without_persisting_prose() {
    let mut visit = Visit {
        depth: 1,
        passage: "Signal Gate".into(),
        snapshots: [
            Observation {
                prose: "The pier is closed.".into(),
                choices: vec![],
            },
            Observation {
                prose: "The pier is closed. Café at dawn.".into(),
                choices: vec![],
            },
        ]
        .into(),
    };
    let mut matches = vec![];
    let body = "🌊\r\nCafé at dawn.\nHidden author line.\n(print: $secret)";
    collect(1, &visit, body, &mut matches);
    assert_eq!(matches.len(), 1);
    let anchor = &matches[0].anchor;
    assert_eq!((anchor.visit, anchor.state, anchor.span), (1, 1, [3, 16]));
    assert!(!serde_json::to_string(anchor).unwrap().contains("Café"));
    matches.clear();
    collect(1, &visit, &format!("{body}\nCafé at dawn."), &mut matches);
    visit.snapshots[1].prose.push_str(" Café at dawn.");
    collect(1, &visit, body, &mut matches);
    assert!(matches.is_empty());
    let long = "界".repeat(512);
    visit.snapshots[1].prose = long.clone();
    collect(
        0,
        &visit,
        &format!("{}\n{long}", "x".repeat(65_024)),
        &mut matches,
    );
    assert!(matches.is_empty());
    collect(0, &visit, &long, &mut matches);
    assert_eq!(matches[0].anchor.span, [0, 512]);
}
