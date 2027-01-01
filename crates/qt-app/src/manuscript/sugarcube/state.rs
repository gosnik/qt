//! A review of one compiled passage. Keep pending values separate from both
//! the editable source and disposable preview overrides until Apply.
use super::{Draft, Reply};
use anyhow::Result;
use qt_novel::sugarcube::{StateForm, StateValue};
use std::sync::Arc;

pub(super) struct Editor {
    form: Arc<StateForm>,
    values: Vec<StateValue>,
    page: usize,
}

pub(super) enum Action {
    Apply,
    Cancel,
}

impl Editor {
    pub(super) fn open(draft: Draft) -> Result<Reply> {
        let name = &draft.source.passages()[draft.selected].name;
        let form = Arc::new(draft.source.state_form(name, &draft.edits)?);
        let values = form.fields().iter().map(|f| f.value.clone()).collect();
        Ok(Reply::State(Self {
            form,
            values,
            page: 0,
        }))
    }

    pub(super) fn apply(
        &self,
        mut draft: Draft,
    ) -> impl FnOnce(&std::path::Path) -> Result<Reply> + Send + 'static {
        let form = self.form.clone();
        let values = self.values.clone();
        move |_| {
            draft.edits = form.apply(&draft.source, &draft.path, &draft.edits, &values)?;
            Ok(Reply::StateEdited(draft))
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, draft: &Draft) -> Option<Action> {
        let name = &draft.source.passages()[draft.selected].name;
        ui.strong(format!("Story state · {name}"));
        if self.values.is_empty() {
            ui.weak("No editable flags or counters here. Edit inventory rules in passage source.");
            return ui
                .button("Back to source")
                .clicked()
                .then_some(Action::Cancel);
        }
        ui.weak("Apply changes flags and counters in this draft. Edit inventory rules in source. Export to save.");
        const PAGE: usize = 12;
        let pages = self.values.len().div_ceil(PAGE);
        if pages > 1 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.label(format!("{} / {pages}", self.page + 1));
                if ui
                    .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                    .clicked()
                {
                    self.page += 1;
                }
            });
        }
        egui::ScrollArea::vertical()
            .id_salt(("state-controls", name, self.page))
            .max_height(370.)
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.).max(1.));
                for (i, (field, value)) in self
                    .form
                    .fields()
                    .iter()
                    .zip(&mut self.values)
                    .enumerate()
                    .skip(self.page * PAGE)
                    .take(PAGE)
                {
                    ui.push_id((name, i), |ui| {
                        ui.separator();
                        ui.label(format!("Line {} · {}", field.line, field.label));
                        ui.horizontal_wrapped(|ui| {
                            match value {
                                StateValue::Flag(flag) => {
                                    ui.selectable_value(flag, true, "True");
                                    ui.selectable_value(flag, false, "False");
                                }
                                StateValue::Counter(n) => {
                                    ui.add(egui::DragValue::new(n));
                                }
                                StateValue::Requires(var) => {
                                    variable(ui, var, self.form.flags());
                                    ui.weak("is true");
                                }
                                StateValue::Forbids(var) => {
                                    variable(ui, var, self.form.flags());
                                    ui.weak("is false");
                                }
                                StateValue::Compare(var, op, n) => {
                                    variable(ui, var, self.form.counters());
                                    ui.label(op.label());
                                    ui.add(egui::DragValue::new(n));
                                }
                                StateValue::Minimum(var, n) => {
                                    variable(ui, var, self.form.counters());
                                    ui.label("at least");
                                    ui.add(egui::DragValue::new(n));
                                }
                            }
                            if field.value != *value && ui.small_button("Reset").clicked() {
                                *value = field.value.clone();
                            }
                        });
                    });
                }
            });
        let changed = self
            .values
            .iter()
            .zip(self.form.fields())
            .any(|(v, f)| *v != f.value);
        let mut action = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(changed, egui::Button::new("Apply to draft"))
                .clicked()
            {
                action = Some(Action::Apply);
            }
            if ui.button("Cancel").clicked() {
                action = Some(Action::Cancel);
            }
        });
        action
    }
}

fn variable(ui: &mut egui::Ui, var: &mut String, names: &[String]) {
    if names.len() == 1 {
        ui.monospace(format!("${var}"));
    } else {
        egui::ComboBox::from_id_salt("state-variable")
            .width(96.)
            .selected_text(format!("${var}"))
            .show_ui(ui, |ui| {
                for name in names {
                    ui.selectable_value(var, name.clone(), format!("${name}"));
                }
            });
    }
}
