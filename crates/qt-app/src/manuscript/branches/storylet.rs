//! One reviewed batch of ordinary reader choices. No automatic navigation.
use super::*;
use qt_novel::Storylet;

#[derive(Default)]
pub(super) struct Form {
    target: String,
    sources: BTreeSet<String>,
    label: String,
    requires: Option<String>,
    repeat: bool,
}

impl Form {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        book: &Book,
        graph: &StoryStructure,
        discoveries: &[String],
    ) -> Option<Storylet> {
        ui.collapsing("Offer a storylet", |ui| {
            ui.weak("Let the reader choose an optional scene from one or more places.");
            scene_picker(
                ui,
                "Optional scene",
                "storylet-scene",
                book,
                &mut self.target,
                false,
            );
            if self.target.is_empty() {
                return None;
            }
            self.sources.remove(&self.target);
            ui.add(
                egui::TextEdit::singleline(&mut self.label)
                    .char_limit(200)
                    .hint_text("Reader choice"),
            );
            ui.label("Offer from · up to 64 scenes");
            egui::ScrollArea::vertical()
                .id_salt("offer-from")
                .max_height(132.)
                .show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    book.scenes.len(),
                    |ui, range| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        for position in range {
                            let scene = &book.scenes[position];
                            let mut checked = self.sources.contains(&scene.id);
                            let allowed =
                                scene.id != self.target && !graph.endings.contains(&scene.id);
                            let title = if scene.title.is_empty() {
                                &scene.id
                            } else {
                                &scene.title
                            };
                            let row = egui::Checkbox::new(
                                &mut checked,
                                format!("{:02}  {title}", position + 1),
                            );
                            if ui
                                .add_enabled(allowed, row)
                                .on_hover_text(&scene.id)
                                .changed()
                            {
                                if checked {
                                    self.sources.insert(scene.id.clone());
                                } else {
                                    self.sources.remove(&scene.id);
                                }
                            }
                        }
                    },
                );
            if !discoveries.is_empty() {
                ui.label("Required discovery");
                egui::ComboBox::from_id_salt("offer-discovery")
                    .selected_text(self.requires.as_deref().unwrap_or("None"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.requires, None, "None");
                        for id in discoveries {
                            ui.selectable_value(&mut self.requires, Some(id.clone()), id);
                        }
                    });
            }
            ui.checkbox(&mut self.repeat, "Offer again after selection");
            if self.sources.is_empty() || self.label.trim().is_empty() {
                ui.weak("Name the choice and select at least one starting scene.");
                return None;
            }
            let offer = Storylet {
                sources: self.sources.clone(),
                label: self.label.trim().to_owned(),
                target: self.target.clone(),
                once: !self.repeat,
                requires: self.requires.clone(),
            };
            ui.strong(format!(
                "“{}” → {}",
                offer.label,
                scene_label(book, &offer.target)
            ));
            let count = offer.sources.len();
            let noun = if count == 1 { "scene" } else { "scenes" };
            ui.label(format!(
                "Add to {count} {noun}. No return choice will be added."
            ));
            ui.collapsing("Review starting scenes", |ui| {
                for id in &offer.sources {
                    ui.label(scene_label(book, id));
                }
            });
            if offer.once {
                ui.weak("Choosing any of these offers hides the others on this path.")
                    .on_hover_text(format!("Public discovery · {}", offer.once_id()));
            }
            ui.weak("Edit each choice separately afterwards.");
            ui.button("Add storylet").clicked().then_some(offer)
        })
        .body_returned
        .flatten()
    }
}
