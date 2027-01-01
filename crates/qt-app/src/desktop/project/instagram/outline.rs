//! Explicit local copy from a reviewed episode. Only the chosen text becomes
//! part of this draft. No continuing link or publication authority is created.
use super::*;
use qt_runtime::qt_extensions::workbench::instagram::outline::Outline;

pub(super) enum Change {
    Episodes(Vec<publisher::Episode>),
    Source(Box<publisher::Binding>, Box<Outline>),
    Applied(Box<Draft>),
}

pub(super) struct Picker {
    episodes: Vec<publisher::Episode>,
    source: Option<(publisher::Binding, Box<Outline>)>,
    indices: [usize; 3],
}

impl Panel {
    pub(super) fn outline_result(&mut self, change: Change) {
        match change {
            Change::Episodes(episodes) => {
                self.outline = Some(Picker {
                    episodes,
                    source: None,
                    indices: [0, 1, 2],
                });
            }
            Change::Source(binding, source) => {
                if let Some(picker) = &mut self.outline {
                    picker.source = Some((*binding, source));
                    picker.indices = [0, 1, 2];
                }
            }
            Change::Applied(draft) => {
                self.draft = *draft;
                self.outline = None;
                self.preview = None;
                self.assistance = Default::default();
                self.message =
                    "Outline copied. Review the card purposes and save your draft.".into();
            }
        }
    }

    pub(super) fn outline_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        ui.heading("Episode transcript");
        if ui.button("Back to carousel").clicked() {
            self.outline = None;
            self.message.clear();
            return;
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let Some(picker) = &mut self.outline else {
            return;
        };
        let mut choose = None;
        let mut apply = None;
        egui::ScrollArea::vertical()
            .id_salt(("outline", picker.source.is_some()))
            .show(ui, |ui| {
                if let Some((episode, source)) = &picker.source {
                    if let Some(target) = review(ui, &self.draft, source, &mut picker.indices) {
                        apply = Some((episode.clone(), source.clone(), picker.indices, target));
                    }
                    if ui.button("Change episode").clicked() {
                        picker.source = None;
                        self.message.clear();
                    }
                } else {
                    ui.label("Choose an episode with a current local release review in Publisher.");
                    for episode in &picker.episodes {
                        if ui.button(&episode.name).clicked() {
                            choose = Some(episode.binding.clone());
                        }
                    }
                }
            });
        if let Some(episode) = choose {
            self.job(ui, runtime, binding, move |b, m, r| {
                let source = b.outline(m, r, &episode)?;
                Ok(Update::Outline(Change::Source(
                    Box::new(episode),
                    Box::new(source),
                )))
            });
        } else if let Some((episode, source, indices, target)) = apply {
            let mut working = self.saved.clone();
            working.draft = self.draft.clone();
            self.job(ui, runtime, binding, move |b, m, r| {
                if matches!(target, Target::Reel) {
                    return Ok(Update::Reel(Box::new(
                        b.create_reel(m, r, &episode, &source, indices)?,
                    )));
                }
                let draft = b.apply_outline(m, r, working, &episode, &source, indices)?;
                Ok(Update::Outline(Change::Applied(Box::new(draft))))
            });
        }
    }
}

pub(super) fn time(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

enum Target {
    Carousel,
    Reel,
}

fn review(
    ui: &mut Ui,
    draft: &Draft,
    source: &Outline,
    indices: &mut [usize; 3],
) -> Option<Target> {
    ui.strong(&source.title);
    ui.weak(format!(
        "Reviewed · {}",
        source.revision.chars().take(12).collect::<String>()
    ))
    .on_hover_text(&source.revision);
    ui.label("Choose three cues in order. Copy into blank card purposes or start a separate Reel. Copies won’t track later edits.");
    if source.cues.len() < 3 {
        ui.label("This transcript needs at least three cues.");
        return None;
    }
    let mut blank = false;
    for (i, index) in indices.iter_mut().enumerate() {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Cue {}", i + 1));
            if let Some(end) = source.cue_end(*index) {
                ui.weak(format!("Ends at {}", time(end)));
            }
        });
        // Long transcripts can have 20,000 cues. A direct number jump also
        // avoids laying out an entire episode in a narrow popup.
        if source.cues.len() > 64 {
            ui.horizontal_wrapped(|ui| {
                let mut number = *index + 1;
                ui.add(
                    egui::DragValue::new(&mut number)
                        .range(1..=source.cues.len())
                        .prefix("Cue "),
                );
                *index = number.saturating_sub(1).min(source.cues.len() - 1);
                ui.label(format!(
                    "of {} · {}",
                    source.cues.len(),
                    time(source.cues[*index].0)
                ));
            });
        } else {
            egui::ComboBox::from_id_salt(("cue", i))
                .selected_text(time(source.cues[*index].0))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (j, (ms, text)) in source.cues.iter().enumerate() {
                        let label = format!(
                            "{} · {}",
                            time(*ms),
                            text.chars().take(28).collect::<String>()
                        );
                        ui.selectable_value(index, j, label);
                    }
                });
        }
        ui.label(&source.cues[*index].1);
        let current = &draft.cards[i].purpose;
        if current.trim().is_empty() {
            blank = true;
        } else {
            ui.weak("Carousel keeps its existing purpose");
            ui.label(current);
        }
    }
    let ordered = indices[0] < indices[1] && indices[1] < indices[2];
    if !ordered {
        ui.label("Select a later cue for each following card.");
    }
    if !blank {
        ui.label("All three cards already have purposes.");
    }
    if ui
        .add_enabled(blank && ordered, egui::Button::new("Fill blank purposes"))
        .clicked()
    {
        return Some(Target::Carousel);
    }
    ui.separator();
    ui.weak("Save these three cues as a private production plan. One shot list per campaign.");
    ui.add_enabled(ordered, egui::Button::new("Create Reel shot list"))
        .clicked()
        .then_some(Target::Reel)
}
