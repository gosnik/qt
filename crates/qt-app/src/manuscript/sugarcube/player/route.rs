//! Reader observations live only for the lifetime of one reviewed draft.
//! Never infer a scene ID, narrator facts or a source span from rendered HTML.
use super::*;
mod evidence;
mod memory;
use qt_novel::{TwineRecovery, TwineRoutePin, TwineRouteRecord};
use qt_novel::{TwineRouteClaim, TwineRouteMemory};
use std::collections::VecDeque;

#[derive(Clone, PartialEq, serde::Serialize)]
struct Observation {
    prose: String,
    choices: Vec<String>,
}
#[derive(Clone, serde::Serialize)]
struct Visit {
    depth: usize,
    passage: String,
    snapshots: VecDeque<Observation>,
}
#[derive(Clone, Default)]
pub(super) struct Route {
    visits: VecDeque<Visit>,
    incomplete: bool,
}

impl Route {
    pub(super) fn observe(&mut self, depth: usize, page: &Page, incomplete: bool) {
        self.incomplete |= incomplete;
        while self
            .visits
            .back()
            .is_some_and(|v| v.depth > depth || (v.depth == depth && v.passage != page.passage))
        {
            self.visits.pop_back();
        }
        if self.visits.back().is_none_or(|v| v.depth != depth) {
            if self.visits.back().map_or(0, |v| v.depth.saturating_add(1)) != depth {
                self.incomplete = true;
            }
            if self.visits.len() >= 64 {
                self.incomplete = true;
                self.visits.pop_front();
            }
            self.visits.push_back(Visit {
                depth,
                passage: page.passage.clone(),
                snapshots: Default::default(),
            });
        }
        let Some(v) = self.visits.back_mut() else {
            return;
        };
        let next = Observation {
            prose: page.prose.clone(),
            choices: page.choices.clone(),
        };
        if v.snapshots.back() != Some(&next) {
            if v.snapshots.len() >= 8 {
                self.incomplete = true;
                v.snapshots.pop_front();
            }
            v.snapshots.push_back(next);
            while self
                .visits
                .iter()
                .flat_map(|v| &v.snapshots)
                .map(|o| o.prose.len() + o.choices.iter().map(String::len).sum::<usize>())
                .sum::<usize>()
                > 2 * 1024 * 1024
            {
                let Some(front) = self.visits.front_mut() else {
                    break;
                };
                self.incomplete = true;
                front.snapshots.pop_front();
                if front.snapshots.is_empty() {
                    self.visits.pop_front();
                }
            }
        }
    }
    fn sequence(&self) -> Result<String> {
        Ok(qt_novel::writer_profile::digest(&serde_json::to_string(
            &self.visits,
        )?))
    }

    fn ui(&self, ui: &mut egui::Ui) {
        ui.weak("Private playtest · up to 2 MiB, 64 visits and 8 visible states per visit. No facts are added to the manuscript.");
        for v in &self.visits {
            ui.collapsing(
                format!(
                    "{} · {} · {} {}",
                    v.depth.saturating_add(1),
                    v.passage,
                    v.snapshots.len(),
                    if v.snapshots.len() == 1 {
                        "state"
                    } else {
                        "states"
                    }
                ),
                |ui| {
                    for snapshot in &v.snapshots {
                        ui.label(&snapshot.prose);
                        if !snapshot.choices.is_empty() {
                            ui.weak(snapshot.choices.join(" · "));
                        }
                    }
                },
            );
        }
    }
    #[cfg(test)]
    pub(super) fn counts(&self) -> Vec<usize> {
        self.visits.iter().map(|v| v.snapshots.len()).collect()
    }
}

// This records a comparison point, never a manuscript claim. The worker
// takes a fresh frame before accepting the exact sequence the author saw.
pub(super) enum Change {
    Pin {
        expected: Option<TwineRouteRecord>,
        replacement: Option<TwineRouteRecord>,
    },
    Memory {
        expected: TwineRouteMemory,
        claim: Option<TwineRouteClaim>,
    },
}
struct Comparison {
    saved: Option<TwineRouteRecord>,
    claim: Option<TwineRouteClaim>,
    can_record: bool,
    entry: memory::Entry,
    candidates: Vec<evidence::Match>,
    current: Option<TwineRoutePin>,
}

pub(super) struct Review {
    route: Route,
    comparison: Result<Option<Comparison>>,
}

impl Review {
    pub(super) fn new(
        route: &Route,
        engine: &qt_core::Engine,
        draft: &Draft,
        runtime: &Runtime,
        change: Option<Change>,
        can_record: bool,
    ) -> Self {
        let compare = || -> Result<Option<Comparison>> {
            let Runtime::Harlowe(review, None) = runtime else {
                return Ok(None);
            };
            let project =
                qt_core::projects::ProjectStore::new(engine.home()).identity(engine.cwd())?;
            let store = TwineRecovery::open(
                &engine.home().root().join("story-memory"),
                engine.cwd(),
                &project,
            )?;
            let current = if route.incomplete || route.visits.is_empty() {
                None
            } else {
                Some(TwineRoutePin {
                    revision: draft.route_revision(review)?,
                    sequence: route.sequence()?,
                })
            };
            let candidates = if current.is_some() {
                evidence::candidates(route, draft)
            } else {
                Vec::new()
            };
            match change {
                Some(Change::Memory { expected, claim }) => {
                    ensure!(
                        can_record,
                        "Story Memory unavailable. Check the Novelist package."
                    );
                    if claim.is_some() {
                        ensure!(
                            current.as_ref() == Some(&expected.record.pin)
                                && candidates
                                    .iter()
                                    .any(|m| expected.record.evidence.as_ref() == Some(&m.anchor)),
                            "The passage or route changed. Review the evidence again."
                        );
                    }
                    let replacement = TwineRouteMemory {
                        record: expected.record.clone(),
                        claim,
                    };
                    store.update_route_memory(draft, Some(&expected), Some(&replacement))?;
                }
                Some(Change::Pin {
                    expected,
                    replacement,
                }) => {
                    if let Some(record) = &replacement {
                        ensure!(
                            Some(&record.pin) == current.as_ref(),
                            "The visible route changed. Review again before pinning."
                        );
                        if let Some(anchor) = &record.evidence {
                            ensure!(
                                candidates.iter().any(|m| m.anchor == *anchor),
                                "The passage match changed. Review the route again."
                            );
                        }
                    }
                    store.update_route_record(draft, expected.as_ref(), replacement.as_ref())?;
                }
                None => {}
            }
            let (saved, claim) = if can_record {
                match store.route_memory(draft)? {
                    Some(m) => (Some(m.record), m.claim),
                    None => (None, None),
                }
            } else {
                (store.route_record(draft)?, None)
            };
            Ok(Some(Comparison {
                saved,
                claim,
                can_record,
                entry: Default::default(),
                candidates,
                current,
            }))
        };
        Self {
            route: route.clone(),
            comparison: compare(),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<Change> {
        self.route.ui(ui);
        let comparison = match &mut self.comparison {
            Ok(Some(c)) => c,
            Ok(None) => {
                ui.weak(
                    "Use Play from the start to pin a route. Test stays private to this session.",
                );
                return None;
            }
            Err(e) => {
                ui.label(format!("Route check unavailable · {e:#}"));
                return None;
            }
        };
        ui.strong("Story Memory · Replay check");
        ui.weak("One private fingerprint per story. Replay the same visits and reveals to compare. No prose, variables or choices are saved.");
        let saved = &comparison.saved;
        if let (Some(old), Some(claim)) = (saved, &comparison.claim)
            && (comparison.current.as_ref() != Some(&old.pin)
                || !comparison
                    .candidates
                    .iter()
                    .any(|m| old.evidence.as_ref() == Some(&m.anchor)))
        {
            ui.weak("Private memory hidden. Replay the matched route and passage to review it. Remove memory before replacing this pin.");
            return memory::remove(ui, old, claim);
        }
        match (&comparison.current, saved) {
            (None, _) => {
                ui.label(
                    "Incomplete capture or runtime error. Restart and review a shorter route.",
                );
            }
            (Some(current), Some(old)) if current == &old.pin => {
                ui.label("Matches the pinned route and story revision.");
                if let Some(anchor) = &old.evidence {
                    if let Some(found) = comparison.candidates.iter().find(|m| &m.anchor == anchor)
                    {
                        ui.strong("Reviewed passage · author only");
                        found.show(ui);
                        if comparison.can_record {
                            if let Some(action) =
                                comparison.entry.ui(ui, old, comparison.claim.as_ref())
                            {
                                return Some(action);
                            }
                            if comparison.claim.is_some() || comparison.entry.editing() {
                                return None;
                            }
                        }
                    } else {
                        ui.weak("Saved evidence no longer resolves.");
                    }
                    if ui.small_button("Forget passage match").clicked() {
                        return Some(Change::Pin {
                            expected: saved.clone(),
                            replacement: Some(TwineRouteRecord {
                                pin: current.clone(),
                                evidence: None,
                            }),
                        });
                    }
                } else {
                    let mut change = None;
                    ui.collapsing("Review passage evidence", |ui| {
                        ui.weak("Author only. A match links visible text to a draft line. It cannot prove what produced the text. No fact or prompt is created.");
                        ui.weak("Up to 64 matches from the first 64 lines of each visited passage.");
                        if comparison.candidates.is_empty() {
                            ui.label("No unique matching lines on this route.");
                        }
                        for found in &comparison.candidates {
                            ui.push_id((found.anchor.visit, found.anchor.state, found.anchor.span), |ui| {
                                ui.separator();
                                found.show(ui);
                                if ui.small_button("Approve passage match").clicked() {
                                    change = Some(Change::Pin {
                                        expected: saved.clone(),
                                        replacement: Some(TwineRouteRecord {pin:current.clone(), evidence:Some(found.anchor.clone())}),
                                    });
                                }
                            });
                        }
                    });
                    if change.is_some() {
                        return change;
                    }
                }
            }
            (Some(current), previous) => {
                if let Some(old) = previous {
                    ui.label(if current.revision != old.pin.revision {
                        "Story or assets changed since pinning."
                    } else {
                        "The visible sequence differs from the pinned route."
                    });
                }
                if previous.as_ref().is_some_and(|old| old.evidence.is_some()) {
                    ui.weak("Replacing this route also removes its saved passage match.");
                }
                if ui
                    .button(if previous.is_some() {
                        "Replace pinned route"
                    } else {
                        "Pin reviewed route"
                    })
                    .clicked()
                {
                    return Some(Change::Pin {
                        expected: saved.clone(),
                        replacement: Some(TwineRouteRecord {
                            pin: current.clone(),
                            evidence: None,
                        }),
                    });
                }
            }
        }
        if saved.is_some()
            && ui
                .button(if saved.as_ref().is_some_and(|r| r.evidence.is_some()) {
                    "Forget pinned route and passage match"
                } else {
                    "Forget pinned route"
                })
                .clicked()
        {
            return Some(Change::Pin {
                expected: saved.clone(),
                replacement: None,
            });
        }
        None
    }
}

#[test]
fn replay_distinguishes_reveals_and_prior_visits_without_author_state() -> Result<()> {
    let mut page = Page {
        passage: "Pier".into(),
        prose: "Café".into(),
        choices: vec!["Read".into()],
        variables: Default::default(),
    };
    let mut route = Route::default();
    route.observe(0, &page, false);
    let first = route.sequence()?;
    page.variables
        .insert("unseen".into(), serde_json::json!(true));
    route.observe(0, &page, false);
    assert_eq!(route.sequence()?, first);
    page.prose.push_str(" at dusk");
    route.observe(0, &page, false);
    let revealed = route.sequence()?;
    assert_ne!(revealed, first);
    let mut other = Route::default();
    other.observe(0, &page, false);
    assert_ne!(other.sequence()?, revealed);
    route.observe(1, &page, false);
    assert_ne!(route.sequence()?, revealed);
    route.observe(0, &page, false);
    assert_eq!(route.sequence()?, revealed);
    assert!(!route.incomplete);
    for i in 0..9 {
        page.choices = vec![i.to_string()];
        route.observe(0, &page, false);
    }
    assert!(route.incomplete);
    Ok(())
}
