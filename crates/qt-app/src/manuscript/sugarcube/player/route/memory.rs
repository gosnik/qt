//! Author interpretation is separate from the match and from manuscript facts.
use super::*;

#[derive(Default)]
pub(super) struct Entry {
    editing: bool,
    property: String,
    value: String,
}

fn change(
    record: &TwineRouteRecord,
    previous: Option<&TwineRouteClaim>,
    claim: Option<TwineRouteClaim>,
) -> Change {
    Change::Memory {
        expected: TwineRouteMemory {
            record: record.clone(),
            claim: previous.cloned(),
        },
        claim,
    }
}

pub(super) fn remove(
    ui: &mut egui::Ui,
    record: &TwineRouteRecord,
    claim: &TwineRouteClaim,
) -> Option<Change> {
    ui.weak("Removing this note permanently deletes the interpretation. The passage match stays.");
    ui.small_button("Remove memory")
        .clicked()
        .then(|| change(record, Some(claim), None))
}

impl Entry {
    pub(super) fn editing(&self) -> bool {
        self.editing
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        record: &TwineRouteRecord,
        claim: Option<&TwineRouteClaim>,
    ) -> Option<Change> {
        if let Some(saved) = claim {
            ui.strong(if saved.approved {
                "Approved · author only"
            } else {
                "For review · author only"
            });
            ui.label(&saved.property);
            ui.label(&saved.value);
            if !saved.approved && ui.button("Approve memory").clicked() {
                return Some(change(
                    record,
                    Some(saved),
                    Some(TwineRouteClaim {
                        approved: true,
                        ..saved.clone()
                    }),
                ));
            }
            return remove(ui, record, saved);
        }
        if !self.editing {
            if ui.button("Add to Story Memory").clicked() {
                self.editing = true;
            }
            return None;
        }
        ui.weak("Author only · Saved with this route. Excluded from prompts, reader facts and publication.");
        ui.add(
            egui::TextEdit::singleline(&mut self.property)
                .hint_text("Property")
                .desired_width(ui.available_width()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.value)
                .hint_text("Author interpretation")
                .desired_width(ui.available_width()),
        );
        let property = self.property.trim();
        let value = self.value.trim();
        let valid = !property.is_empty()
            && !value.is_empty()
            && property.len() <= 128
            && value.len() <= 1024
            && !property.chars().chain(value.chars()).any(char::is_control);
        if property.len() > 128 || value.len() > 1024 {
            ui.label("Use up to 128 bytes for the property and 1,024 for the interpretation.");
        }
        if ui
            .add_enabled(valid, egui::Button::new("Stage memory"))
            .clicked()
        {
            return Some(change(
                record,
                None,
                Some(TwineRouteClaim {
                    property: property.into(),
                    value: value.into(),
                    approved: false,
                }),
            ));
        }
        if ui.small_button("Cancel").clicked() {
            *self = Self::default();
        }
        None
    }
}
