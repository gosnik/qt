//! A private portrait draft and a separate reviewed export. Never changes the carousel review or publication.
use super::*;
pub(super) use qt_runtime::qt_extensions::workbench::instagram::story::{
    Draft as PortraitDraft, Session,
};

pub(super) struct Editor {
    session: Session,
    original: PortraitDraft,
    pub(super) preview: Option<(String, egui::TextureHandle)>,
    pub(super) exported: bool,
    discard: bool,
}

impl Editor {
    pub(super) fn new(session: Session) -> Self {
        Self {
            original: session.draft.clone(),
            session,
            preview: None,
            exported: false,
            discard: false,
        }
    }
}

impl Panel {
    pub(super) fn story_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(editor) = &mut self.story else {
            return;
        };
        ui.heading(format!("Story · Card {}", editor.session.draft.card + 1));
        if ui.button("Back to carousel").clicked() {
            if editor.session.draft == editor.original {
                self.story = None;
                self.message.clear();
                return;
            }
            editor.discard = true;
        }
        if editor.discard {
            ui.label("Leave without saving your Story edits?");
            if ui.button("Discard edits").clicked() {
                self.story = None;
                self.message.clear();
                return;
            }
            if ui.button("Keep editing").clicked() {
                editor.discard = false;
            }
            return;
        }
        if editor.session.needs_decision() {
            egui::ScrollArea::vertical()
                .id_salt("story-recovery")
                .show(ui, |ui| {
                    ui.strong("Photo changed or carousel updated");
                    ui.label("Check the current image before exporting.");
                    ui.label(format!(
                        "Previous · {}",
                        editor.session.previous_source().unwrap_or_default()
                    ));
                    ui.label(format!(
                        "Current · {}",
                        self.saved.draft.cards[editor.session.draft.card].source
                    ));
                    ui.label(&editor.session.draft.caption);
                    ui.weak("Save Story draft replaces the previous copy.");
                    if ui.button("Use saved text and crop").clicked() {
                        editor.session.resume(true);
                    }
                    if ui.button("Start fresh").clicked() {
                        editor.session.resume(false);
                        editor.original = editor.session.draft.clone();
                    }
                });
            return;
        }
        let mut save = None;
        let mut prepare = None;
        let mut export = None;
        let scroll = egui::ScrollArea::vertical().id_salt(("story", editor.preview.is_some()));
        scroll.show(ui, |ui| {
            if let Some((revision, texture)) = &editor.preview {
                let width = ui.available_width().min(216.);
                let response = ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::vec2(width, width * 16. / 9.)),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Image,
                        response.enabled(),
                        &editor.session.draft.description,
                    )
                });
                ui.weak(format!(
                    "{} × {} · JPEG",
                    texture.size()[0],
                    texture.size()[1]
                ));
                ui.strong("Story caption");
                ui.label(&editor.session.draft.caption);
                ui.strong("Image description");
                ui.label(&editor.session.draft.description);
                ui.weak("Export this photo and both text files to the project. Nothing is posted.");
                if ui
                    .add_enabled(!editor.exported, egui::Button::new("Export Story"))
                    .clicked()
                {
                    export = Some((editor.session.clone(), revision.clone()));
                }
                if ui.button("Edit Story").clicked() {
                    editor.preview = None;
                    editor.exported = false;
                    self.message.clear();
                }
            } else {
                ui.label(&self.saved.draft.cards[editor.session.draft.card].source);
                ui.weak("Save privately to keep your edits after closing QT.");
                let draft = &mut editor.session.draft;
                let mut edited = ui
                    .add(egui::Slider::new(&mut draft.x, 0..=1000).text("Horizontal"))
                    .changed();
                edited |= ui
                    .add(egui::Slider::new(&mut draft.y, 0..=1000).text("Vertical"))
                    .changed();
                for (label, text, hint) in [
                    (
                        "Story caption",
                        &mut draft.caption,
                        "Caption for this Story",
                    ),
                    (
                        "Image description",
                        &mut draft.description,
                        "Describe the portrait crop",
                    ),
                ] {
                    ui.label(label);
                    edited |= ui
                        .add(
                            TextEdit::singleline(text)
                                .id_salt(("portrait", label))
                                .hint_text(hint)
                                .desired_width(f32::INFINITY),
                        )
                        .changed();
                }
                if edited {
                    self.message.clear();
                }
                let saved = editor.session.saved();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!saved, egui::Button::new("Save Story draft"))
                        .clicked()
                    {
                        save = Some(editor.session.clone());
                    }
                    if ui.button("Preview Story").clicked() {
                        prepare = Some(editor.session.clone());
                    }
                });
                if saved && self.message.is_empty() {
                    ui.weak("Saved draft");
                }
            }
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
        });
        if let Some(session) = save {
            self.job(ui, runtime, binding, move |b, m, r| {
                Ok(Update::Story(Box::new(b.save_story(m, r, &session)?), true))
            });
        } else if let Some(session) = prepare {
            self.job(ui, runtime, binding, move |b, m, r| {
                let portrait = b.preview_story(m, r, &session)?;
                let image = image::load_from_memory(&portrait.jpeg)?.into_rgb8();
                Ok(Update::Portrait(
                    portrait.revision,
                    egui::ColorImage::from_rgb(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    ),
                ))
            });
        } else if let Some((session, revision)) = export {
            self.job(ui, runtime, binding, move |b, m, r| {
                Ok(Update::Exported(
                    b.export_story(m, r, &session, &revision)?
                        .display()
                        .to_string(),
                ))
            });
        }
    }
}
