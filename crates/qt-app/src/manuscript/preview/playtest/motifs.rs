//! Search the immutable, bounded playtest snapshot. No reader or disk mutation.
use super::*;
use qt_novel::{MotifMatches, Playtest};

#[derive(Default)]
pub(super) struct Search {
    phrase: String,
    results: Option<Result<MotifMatches>>,
    index: usize,
}

impl Search {
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, run: &Playtest) -> Option<(usize, usize)> {
        let mut jump = None;
        ui.collapsing("Find a motif", |ui| {
            ui.weak(
                "Exact words in this saved run only. Case matters. Rerun playtests after edits.",
            );
            if !matches!(run.stop, PlayStop::Ending) {
                ui.weak("This run stopped before an ending. Only visited passages are included.");
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.phrase)
                    .hint_text("Repeated phrase")
                    .char_limit(128),
            );
            if field.changed() {
                self.results = None;
            }
            let search = ui.add_enabled(
                !self.phrase.trim().is_empty(),
                egui::Button::new("Find phrase"),
            );
            if search.clicked()
                || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.results = Some(run.motifs(&self.phrase));
                self.index = 0;
            }
            let Some(result) = &self.results else { return };
            let matches = match result {
                Err(error) => {
                    ui.colored_label(ui.visuals().warn_fg_color, error.to_string());
                    return;
                }
                Ok(matches) => matches,
            };
            if matches.hits.is_empty() {
                ui.weak("No exact matches in this run.");
                return;
            }
            if matches.truncated {
                ui.weak("Only the first 512 matches are shown.");
            }
            let total = matches.hits.len();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.index > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.index -= 1;
                }
                ui.label(format!("{} / {total}", self.index + 1));
                if ui
                    .add_enabled(self.index + 1 < total, egui::Button::new("Next"))
                    .clicked()
                {
                    self.index += 1;
                }
            });
            let hit = &matches.hits[self.index];
            ui.strong(short(&run.visits[hit.visit - 1].title));
            ui.label(format!(
                "Visit {} · characters {}–{}",
                hit.visit,
                hit.chars.start + 1,
                hit.chars.end
            ));
            ui.label(&hit.excerpt);
            if ui.button("Inspect visit").clicked() {
                jump = Some((hit.visit - 1, hit.bytes.start / 2048));
            }
        });
        jump
    }
}
