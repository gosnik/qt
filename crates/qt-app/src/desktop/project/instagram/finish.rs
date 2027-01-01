//! Local handoff of a finished cut. Keep the production plan separate.
use super::*;
use qt_runtime::qt_extensions::workbench::instagram::finish;
use std::sync::Arc;

pub(super) type Review = Arc<finish::Review>;

#[derive(Default)]
pub(super) struct Editor {
    draft: finish::Draft,
    seconds: String,
    pub(super) review: Option<(Review, egui::TextureHandle)>,
    pub(super) exported: bool,
    discard: bool,
}

enum Action {
    Prepare(finish::Draft),
    Play(Review),
    Export(Review),
}

fn cover_time(raw: &str) -> Result<u64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(0);
    }
    let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
    anyhow::ensure!(
        whole.bytes().all(|b| b.is_ascii_digit())
            && fraction.len() <= 3
            && fraction.bytes().all(|b| b.is_ascii_digit()),
        "Enter seconds such as 2.500"
    );
    let seconds = whole
        .parse::<u64>()
        .context("Enter the cover time in seconds")?;
    anyhow::ensure!(seconds < 120, "Choose a frame before 120 seconds");
    Ok(seconds * 1000 + format!("{fraction:0<3}").parse::<u64>()?)
}

impl Panel {
    pub(super) fn finish_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(editor) = &mut self.finish else {
            return;
        };
        ui.heading("Finished Reel");
        if ui.button("Back to carousel").clicked() {
            let d = &editor.draft;
            if editor.exported
                || [
                    &d.video,
                    &d.subtitles,
                    &d.caption,
                    &d.description,
                    &editor.seconds,
                ]
                .iter()
                .all(|t| t.is_empty())
            {
                self.finish = None;
                self.message.clear();
                return;
            }
            editor.discard = true;
        }
        if editor.discard {
            ui.label("Leave without exporting this Reel?");
            if ui.button("Discard edits").clicked() {
                self.finish = None;
                self.message.clear();
                return;
            }
            if ui.button("Keep editing").clicked() {
                editor.discard = false;
            }
            return;
        }
        let mut action = None;
        let scroll =
            egui::ScrollArea::vertical().id_salt(("finished-reel", editor.review.is_some()));
        scroll.show(ui, |ui| {
            if let Some((review, texture)) = &editor.review {
                let draft = review.draft();
                ui.strong(&draft.video);
                ui.weak(format!(
                    "{} × {} · {} · {} cues",
                    review.width,
                    review.height,
                    outline::time(review.duration_ms),
                    review.cue_count
                ))
                .on_hover_text(&review.video_hash);
                let width = ui.available_width().min(144.);
                let image = ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::vec2(width, width * 16. / 9.)),
                );
                image.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Image,
                        image.enabled(),
                        &draft.description,
                    )
                });
                ui.strong(format!("Cover · {}", outline::time(draft.cover_ms)));
                ui.label(&draft.description);
                ui.strong("Reel caption");
                ui.label(&draft.caption);
                ui.collapsing("Timed subtitles", |ui| {
                    ui.label(&draft.subtitles);
                    ui.add(egui::Label::new(&review.subtitles).selectable(true).wrap());
                });
                ui.weak(concat!(
                    "Check the cut and subtitle timing. Export includes the original MP4 ",
                    "with metadata, cover, SRT and both texts. Nothing is posted."
                ));
                let mut edit = false;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Play Reel")
                        .on_hover_text("Open the original video in FFplay")
                        .clicked()
                    {
                        action = Some(Action::Play(review.clone()));
                    }
                    edit = ui.button("Edit Reel").clicked();
                    if ui
                        .add_enabled(!editor.exported, egui::Button::new("Export Reel"))
                        .clicked()
                    {
                        action = Some(Action::Export(review.clone()));
                    }
                });
                if edit {
                    editor.review = None;
                    editor.exported = false;
                    self.message.clear();
                }
            } else {
                ui.weak(concat!(
                    "Choose project files. Use a vertical 9:16 H.264 MP4 ",
                    "up to two minutes and an SRT timed to this cut."
                ));
                let d = &mut editor.draft;
                for (label, value, hint) in [
                    ("Finished MP4", &mut d.video, "video/reel.mp4"),
                    ("Subtitles", &mut d.subtitles, "video/captions.srt"),
                    ("Cover seconds", &mut editor.seconds, "0.000"),
                    ("Reel caption", &mut d.caption, "Caption for this cut"),
                    (
                        "Cover description",
                        &mut d.description,
                        "Describe the selected frame",
                    ),
                ] {
                    ui.label(label);
                    if ui
                        .add(
                            TextEdit::singleline(value)
                                .id_salt(("finish", label))
                                .hint_text(hint)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        self.message.clear();
                    }
                }
                if ui.button("Review Reel").clicked() {
                    match cover_time(&editor.seconds) {
                        Ok(ms) => {
                            d.cover_ms = ms;
                            action = Some(Action::Prepare(d.clone()));
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
                ui.weak(concat!(
                    "Local handoff only. This form is temporary. ",
                    "Check account eligibility in Instagram."
                ));
            }
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
        });
        if let Some(action) = action {
            let version = self.saved.version;
            self.job(ui, runtime, binding, move |b, m, r| match action {
                Action::Prepare(draft) => {
                    let review = b.review_reel(m, r, version, &draft)?;
                    let rgb = image::load_from_memory(&review.cover)?.into_rgb8();
                    let cover = egui::ColorImage::from_rgb(
                        [rgb.width() as usize, rgb.height() as usize],
                        rgb.as_raw(),
                    );
                    Ok(Update::Cut(Arc::new(review), cover))
                }
                Action::Play(review) => {
                    b.play_finished_reel(m, r, &review)?;
                    Ok(Update::Played)
                }
                Action::Export(review) => Ok(Update::Exported(
                    b.export_finished_reel(m, r, &review)?.display().to_string(),
                )),
            });
        }
    }
}
