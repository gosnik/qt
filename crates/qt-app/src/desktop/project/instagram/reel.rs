//! Local production notes. The saved copy is independent of the live episode.
use super::*;
pub(super) use qt_runtime::qt_extensions::workbench::instagram::reel::Reel as Plan;

pub(super) struct Editor {
    saved: Plan,
    draft: Plan,
    selected: usize,
    review: Option<String>,
    discard: bool,
}

impl Editor {
    pub(super) fn new(saved: Plan) -> Self {
        Self {
            draft: saved.clone(),
            saved,
            selected: 0,
            review: None,
            discard: false,
        }
    }
}

impl Panel {
    pub(super) fn reel_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(editor) = &mut self.reel else { return };
        let dirty = editor.saved != editor.draft;
        ui.heading("Reel shot list");
        if ui.button("Back to carousel").clicked() {
            if !dirty {
                self.reel = None;
                self.message.clear();
                return;
            }
            editor.discard = true;
        }
        if editor.discard {
            ui.label("Leave without saving your directions?");
            if ui.button("Discard edits").clicked() {
                self.reel = None;
                self.message.clear();
                return;
            }
            if ui.button("Keep editing").clicked() {
                editor.discard = false;
            }
            return;
        }
        ui.label(if !self.message.is_empty() {
            &self.message
        } else if dirty {
            "Unsaved changes"
        } else {
            "Private shot list"
        });
        let mut save = None;
        let mut export = None;
        let scroll = egui::ScrollArea::vertical().id_salt(("reel-plan", editor.review.is_some()));
        scroll.show(ui, |ui| {
            if let Some(text) = &editor.review {
                ui.strong("Text export");
                ui.weak("Only this text goes into the project. No video or post is created.");
                if ui.button("Edit shot list").clicked() {
                    editor.review = None;
                    self.message.clear();
                    return;
                }
                ui.separator();
                ui.add(egui::Label::new(text.as_str()).selectable(true).wrap());
                ui.separator();
                if ui.button("Export shot list").clicked() {
                    export = Some(editor.saved.clone());
                }
                return;
            }
            ui.strong(editor.saved.title());
            ui.weak(format!(
                "Source copy · {}",
                editor.saved.revision().chars().take(12).collect::<String>()
            ))
            .on_hover_text(editor.saved.revision());
            ui.horizontal_wrapped(|ui| {
                for i in 0..3 {
                    ui.selectable_value(&mut editor.selected, i, format!("Shot {}", i + 1));
                }
            });
            let i = editor.selected;
            let cue = &editor.saved.cues()[i];
            ui.weak(format!(
                "{} – {}",
                outline::time(cue.start_ms),
                outline::time(cue.end_ms)
            ));
            ui.label(&cue.words);
            ui.separator();

            let notes = &mut editor.draft.directions[i];
            let mut edited = false;
            for (label, value, hint) in [
                ("Visual direction", &mut notes.visual, "What should we see?"),
                (
                    "Accessibility",
                    &mut notes.accessibility,
                    "Caption, contrast or description",
                ),
            ] {
                ui.label(label);
                edited |= ui
                    .add(
                        TextEdit::singleline(value)
                            .id_salt(("reel-note", i, label))
                            .hint_text(hint)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
            }
            ui.label("Reel caption");
            edited |= ui
                .add(
                    TextEdit::multiline(&mut editor.draft.caption)
                        .id_salt("reel-caption")
                        .desired_width(f32::INFINITY)
                        .desired_rows(3),
                )
                .changed();
            if edited {
                self.message.clear();
            }
            let changed = editor.saved != editor.draft;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(changed, egui::Button::new("Save shot list"))
                    .clicked()
                {
                    save = Some(editor.draft.clone());
                }
                if ui
                    .add_enabled(!changed, egui::Button::new("Review shot list"))
                    .clicked()
                {
                    match editor.saved.handoff() {
                        Ok(text) => {
                            editor.review = Some(text);
                            self.message.clear();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
            });
            ui.weak("Private production notes. Save before reviewing the text export.");
        });
        if let Some(plan) = save {
            self.job(ui, runtime, binding, move |b, m, r| {
                Ok(Update::Reel(Box::new(b.save_reel(m, r, plan)?)))
            });
        } else if let Some(plan) = export {
            self.job(ui, runtime, binding, move |b, m, r| {
                Ok(Update::Exported(
                    b.export_reel(m, r, &plan)?.display().to_string(),
                ))
            });
        }
    }
}
