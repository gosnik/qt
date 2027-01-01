//! Explicit, local comparison. Captured drafts never join model samples.
use super::*;
use std::sync::Weak;
use store::{Candidate, Correction, Corrections, DraftPin};

pub(super) enum Task {
    Pin(PathBuf, Revision, Weak<()>, String, Option<[usize; 2]>),
    Compare(Arc<DraftPin>, Weak<()>, String),
    Count(Arc<Corrections>, Arc<Correction>),
    Approve {
        sources: Vec<Evidence>,
        markers: Vec<Weak<()>>,
        note: String,
        avoid: bool,
    },
}
pub(super) enum Outcome {
    Pinned(Arc<DraftPin>, Revision),
    Compared(Arc<Correction>),
    Counted(Arc<Corrections>, Vec<Candidate>),
    Approved(Profile),
}

fn live(marker: &Weak<()>) -> Result<()> {
    ensure!(
        marker.strong_count() > 0,
        "The editor changed. Check the passage again."
    );
    Ok(())
}

impl Task {
    pub(super) fn run(self, access: &EditorFiles, expected: Option<Profile>) -> Result<Outcome> {
        match self {
            Self::Pin(path, session, marker, text, span) => {
                ensure!(is_markdown(&path), "Open a Markdown document.");
                access.load(&path)?;
                let pin = DraftPin::capture(path, &text, span)?;
                live(&marker)?;
                Ok(Outcome::Pinned(Arc::new(pin), session))
            }
            Self::Compare(pin, marker, revision) => {
                let saved = access.load(&pin.path)?.contents;
                ensure!(
                    digest(&saved) == revision,
                    "Disk contents changed. Review the editor first."
                );
                let change = pin.compare(&saved)?;
                live(&marker)?;
                Ok(Outcome::Compared(Arc::new(change)))
            }
            Self::Count(records, change) => {
                ensure!(
                    !stale(access, &change.evidence),
                    "Edited passage changed. Compare again."
                );
                let mut records = (*records).clone();
                records.record((*change).clone())?;
                let candidates = records.candidates();
                Ok(Outcome::Counted(Arc::new(records), candidates))
            }
            Self::Approve {
                sources,
                markers,
                note,
                avoid,
            } => {
                let mut profile = expected.clone().unwrap_or_else(|| Profile {
                    name: "Project voice".into(),
                    ..Default::default()
                });
                let notes = if avoid {
                    &mut profile.avoid
                } else {
                    &mut profile.preserve
                };
                ensure!(
                    !notes.lines().any(|line| line.trim() == note),
                    "This note is already approved."
                );
                if !notes.is_empty() {
                    notes.push('\n');
                }
                notes.push_str(&note);
                for e in &sources {
                    ensure!(
                        !stale(access, e),
                        "Correction source changed. Clear comparisons and review the new revision."
                    );
                }
                profile.sources.extend(sources);
                for marker in &markers {
                    live(marker)?;
                }
                Ok(Outcome::Approved(store::save(
                    access.root(),
                    expected.as_ref(),
                    profile,
                )?))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    pin: Option<(Arc<DraftPin>, Revision)>,
    comparison: Option<Arc<Correction>>,
    records: Arc<Corrections>,
    candidates: Vec<Candidate>,
    selected: usize,
    note: String,
    avoid: bool,
    counted: bool,
}

impl Panel {
    pub(super) fn receive(&mut self, result: Outcome) {
        match result {
            Outcome::Pinned(pin, session) => self.pin = Some((pin, session)),
            Outcome::Compared(change) => self.comparison = Some(change),
            Outcome::Counted(records, candidates) => {
                self.records = records;
                self.candidates = candidates;
                self.pin = None;
                self.comparison = None;
                self.counted = true;
                self.select(0);
            }
            Outcome::Approved(_) => {}
        }
    }
    pub(super) fn approved(&mut self) {
        if self.candidates.len() <= 1 {
            *self = Self::default();
        } else {
            self.candidates.remove(self.selected);
            self.select(self.selected.min(self.candidates.len() - 1));
        }
    }
    fn select(&mut self, index: usize) {
        self.selected = index;
        self.note.clear();
        self.avoid = false;
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        clean_notes: bool,
    ) -> Option<Job> {
        let mut task = None;
        ui.collapsing("Learn from corrections · local", |ui| {
            task = self.body(ui, files, clean_notes);
        });
        task.map(|t| Job::Correction(Box::new(t)))
    }
    fn body(&mut self, ui: &mut egui::Ui, files: &Files, clean_notes: bool) -> Option<Task> {
        let mut task = None;
        ui.weak("Pin a draft, edit it in the same tab, then save and compare. Drafts and comparisons stay in this session.");
        if let Some((pin, session)) = &self.pin {
            ui.strong(format!("Pinned · {}", pin.path.display()));
            if let Some(change) = &self.comparison {
                ui.label(format!("{} edits · saved revision", change.changes.len()));
                egui::ScrollArea::vertical()
                    .id_salt("correction_diff")
                    .max_height(130.)
                    .show(ui, |ui| {
                        for item in &change.changes {
                            show_change(ui, &item.before, &item.after);
                        }
                    });
                if ui.button("Count these edits").clicked() {
                    task = Some(Task::Count(self.records.clone(), change.clone()));
                }
            } else if let Some(doc) = files
                .active()
                .filter(|d| d.path() == pin.path && d.session() == *session)
            {
                let ready = !doc.conflict() && !doc.dirty() && !doc.saving();
                if !ready {
                    ui.weak("Save your edit and resolve any conflicts first.");
                }
                if ui
                    .add_enabled(ready, egui::Button::new("Compare saved edit"))
                    .clicked()
                {
                    task = Some(Task::Compare(
                        pin.clone(),
                        doc.revision_marker(),
                        digest(doc.text()),
                    ));
                }
            } else {
                ui.weak("Return to the original editor tab.");
            }
            if ui.small_button("Discard pin").clicked() {
                self.pin = None;
                self.comparison = None;
            }
        } else if let Some(doc) = files
            .active()
            .filter(|d| is_markdown(d.path()) && !d.conflict() && !d.saving())
        {
            ui.horizontal_wrapped(|ui| {
                for (label, selected) in [("Pin selection", true), ("Pin whole draft", false)] {
                    let ready = if selected {
                        files.selected_excerpt().is_some_and(|s| s.len() <= LIMIT)
                    } else {
                        doc.text().len() <= LIMIT
                    };
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        let span = if selected {
                            files.atlas_selection().map(|mut s| {
                                s.sort();
                                s
                            })
                        } else {
                            None
                        };
                        task = Some(Task::Pin(
                            doc.path().to_owned(),
                            doc.session(),
                            doc.revision_marker(),
                            doc.text().to_owned(),
                            span,
                        ));
                    }
                }
            });
        }
        if self.counted {
            ui.separator();
            ui.weak("Occurrences count within and across files. A new comparison replaces the previous one for that file.");
            if self.candidates.is_empty() {
                ui.label("No repeated edits yet. Compare another file to look for a pattern.");
            } else if self.pin.is_none() {
                if self.candidates.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(self.selected > 0, egui::Button::new("Previous"))
                            .clicked()
                        {
                            self.select(self.selected - 1);
                        }
                        ui.label(format!(
                            "Pattern {} / {}",
                            self.selected + 1,
                            self.candidates.len()
                        ));
                        if ui
                            .add_enabled(
                                self.selected + 1 < self.candidates.len(),
                                egui::Button::new("Next"),
                            )
                            .clicked()
                        {
                            self.select(self.selected + 1);
                        }
                    });
                }
                let candidate = &self.candidates[self.selected];
                ui.strong(format!("{} occurrences", candidate.count));
                show_change(ui, &candidate.before, &candidate.after);
                let mut current = true;
                let mut markers = Vec::new();
                for e in candidate.sources() {
                    ui.weak(e.path.display().to_string());
                    if let Some(doc) = files.documents.get(&e.path) {
                        current &= !doc.dirty() && !doc.saving() && !doc.conflict();
                        markers.push(doc.revision_marker());
                    }
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.avoid, false, "Preserve");
                    ui.selectable_value(&mut self.avoid, true, "Avoid");
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.note)
                        .desired_width(f32::INFINITY)
                        .hint_text("Write the preference in your own words")
                        .char_limit(512),
                );
                if !clean_notes {
                    ui.weak("Save or reload your other guidance before approving.");
                }
                if !current {
                    ui.weak("Save the source documents and resolve conflicts first.");
                }
                let note = self.note.trim();

                if ui
                    .add_enabled(
                        clean_notes && current && !note.is_empty() && note.len() <= 512,
                        egui::Button::new("Approve preference"),
                    )
                    .clicked()
                    && let Ok(sources) = candidate.evidence(note, self.avoid)
                {
                    task = Some(Task::Approve {
                        sources,
                        markers,
                        note: note.to_owned(),
                        avoid: self.avoid,
                    });
                }
            }
            if ui.small_button("Clear comparisons").clicked() {
                *self = Self::default();
            }
        }
        task
    }
}
fn show_change(ui: &mut egui::Ui, before: &str, after: &str) {
    ui.label(format!(
        "{} → {}",
        if before.is_empty() {
            "(insert)"
        } else {
            before
        },
        if after.is_empty() { "(delete)" } else { after }
    ));
}
