//! Read-only snapshot of the current plan, timed text and editable chapter starts.
use super::{Panel, Prepared, Tab, Ui, authoring::precise};
pub(super) use qt_runtime::qt_extensions::workbench::publisher::authoring::Coverage as Report;
use qt_runtime::qt_extensions::workbench::publisher::authoring::{CueMatch, MatchKind};

fn cue(ui: &mut Ui, p: &Prepared, index: usize) {
    if let Some(c) = p.transcript().cues().get(index) {
        ui.weak(format!(
            "Cue {} · {}–{}",
            index + 1,
            precise(c.start_ms),
            precise(c.end_ms)
        ));
        ui.label(&c.text);
    }
}

fn numbers(items: &[usize]) -> String {
    items
        .iter()
        .take(12)
        .map(|i| (i + 1).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl Panel {
    pub(super) fn coverage_ui(&mut self, ui: &mut Ui, p: &Prepared) {
        if ui.button("Back to review").clicked() {
            self.coverage = None;
            return;
        }
        let Some(report) = &self.coverage else { return };
        ui.heading("Audience promise");
        ui.label(&report.promise);
        ui.weak("Snapshot of saved script and timed text. Word matches can miss paraphrases. Check the footage before judging the promise.");
        let absent = report
            .terms
            .iter()
            .filter(|t| t.cues.is_empty())
            .map(|t| t.word.as_str())
            .collect::<Vec<_>>();
        if !absent.is_empty() {
            ui.label(format!("Not in captions · {}", absent.join(", ")));
        }
        if report.terms_truncated {
            ui.weak("Showing a limited selection of words.");
        }
        ui.collapsing("Word matches", |ui| {
            for term in &report.terms {
                ui.strong(&term.word);
                if term.beats.is_empty() {
                    ui.weak("No script match");
                } else {
                    ui.label(format!("Beats · {}", numbers(&term.beats)));
                }
                if term.cues.is_empty() {
                    ui.weak("No caption match");
                } else {
                    ui.label(format!("Cues · {}", numbers(&term.cues)));
                }
                if term.cues.len() > 12 || term.beats.len() > 12 {
                    ui.weak("First 12 matches shown.");
                }
            }
        });
        ui.separator();
        let mut open = None;
        for (index, row) in report.beats.iter().enumerate() {
            ui.push_id(&row.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} · {}", index + 1, row.title));
                    if row.moved {
                        ui.label("Moved");
                    }
                    if row.conflict {
                        ui.colored_label(ui.visuals().warn_fg_color, "Overlapping assignment");
                    }
                    if ui.small_button("Edit beat").clicked() {
                        open = Some(index);
                    }
                });
                ui.weak(format!(
                    "Plan {}–{}",
                    precise(row.planned_start_ms),
                    precise(row.planned_end_ms)
                ));
                if let Some(actual) = &row.actual {
                    ui.label(format!(
                        "Cut {}–{}",
                        precise(actual.start),
                        precise(actual.end)
                    ));
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, "Missing cue range");
                }
                match row.assignment {
                    CueMatch::Found(first, last, kind) => {
                        let reason = match kind {
                            MatchKind::Exact => "Matching wording",
                            MatchKind::Similar => "Similar wording",
                            MatchKind::Title => "Title match only",
                        };
                        ui.label(format!("{reason} · cues {}–{}", first + 1, last + 1));
                        if (first, last) != (row.first, row.last) {
                            ui.weak(
                                "Different from the assigned timing. Check Match beats to cut.",
                            );
                        }
                    }
                    CueMatch::Missing => {
                        ui.label("No wording or title match");
                    }
                    CueMatch::Ambiguous => {
                        ui.label("Several possible matches");
                    }
                }
                if row.actual.is_some() {
                    ui.collapsing("Assigned captions", |ui| {
                        for i in (row.first..=row.last).take(12) {
                            cue(ui, p, i);
                        }
                        if row.last.saturating_sub(row.first) >= 12 {
                            ui.weak("First 12 cues shown. See Transcript for the rest.");
                        }
                    });
                }
                ui.separator();
            });
        }
        ui.strong(format!("Unassigned captions · {}", report.unassigned.len()));
        if !report.unassigned.is_empty() {
            ui.collapsing("Review unassigned cues", |ui| {
                for &i in report.unassigned.iter().take(30) {
                    cue(ui, p, i);
                }
                if report.unassigned.len() > 30 {
                    ui.weak("First 30 shown. See Transcript for the rest.");
                }
            });
        }
        ui.strong(format!("Draft chapter issues · {}", report.chapters.len()));
        for issue in &report.chapters {
            let title = issue
                .beat
                .and_then(|i| report.beats.get(i))
                .map(|b| b.title.as_str())
                .unwrap_or("Release draft");
            ui.label(format!("{title} · {}", issue.reason));
            if let Some(ch) = issue
                .chapter
                .and_then(|i| self.draft.metadata.copy.chapters.get(i))
            {
                ui.weak(format!("{} · cue {}", ch.title, ch.cue.saturating_add(1)));
            }
        }
        if let Some(index) = open {
            self.plan.selected = index;
            self.plan.matches = None;
            self.plan.assistance = None;
            self.tab = Tab::Script;
            self.coverage = None;
        }
    }
}
