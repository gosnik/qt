//! Local cue frames belong to the prepared episode. Choosing a frame only
//! changes the file proposed for the next preparation.
use super::*;
use qt_runtime::qt_extensions::workbench::publisher::{ThumbnailCandidate, ThumbnailDraft};

const PAGE: usize = 3;

#[derive(Default)]
pub(super) struct State {
    open: bool,
    frames: Vec<(Arc<ThumbnailCandidate>, egui::TextureHandle)>,
    draft: Option<ThumbnailDraft>,
    selected: Option<usize>,
    filename: String,
}

pub(super) enum Change {
    Page(Vec<ThumbnailCandidate>, Option<ThumbnailDraft>),
    Use(ThumbnailDraft),
}

fn timestamp(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}

impl Panel {
    pub(super) fn thumbnail_result(&mut self, ui: &Ui, change: Change) {
        match change {
            Change::Use(saved) => {
                self.notice = format!(
                    "Selected {} at {}. Prepare again to review this thumbnail.",
                    saved.path,
                    timestamp(saved.time_ms)
                );
                self.sources.thumbnail = saved.path;
                self.tab = Tab::Files;
                self.consent = false;
                self.thumbnails = State::default();
            }
            Change::Page(frames, draft) => {
                self.thumbnails = State {
                    open: true,
                    draft,
                    frames: frames
                        .into_iter()
                        .map(|frame| {
                            let image = egui::ColorImage::from_rgb(frame.size(), frame.rgb());
                            let texture = ui.ctx().load_texture(
                                "thumbnail candidate",
                                image,
                                egui::TextureOptions::LINEAR,
                            );
                            (Arc::new(frame), texture)
                        })
                        .collect(),
                    ..Default::default()
                };
            }
        }
    }

    fn thumbnail_page(
        &mut self,
        runtime: &Runtime,
        binding: &Binding,
        p: Arc<Prepared>,
        start: usize,
    ) {
        self.job(runtime, binding, move |b, m, r| {
            let saved = b.thumbnail_draft(m, r, &p)?;
            let frames = (start..(start + PAGE).min(p.transcript().cues().len()))
                .map(|cue| b.thumbnail_preview(m, r, &p, cue))
                .collect::<anyhow::Result<Vec<_>>>()?;
            Ok(Update::Thumbnails(Change::Page(frames, saved)))
        });
    }

    pub(super) fn thumbnail_choices(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        p: &Arc<Prepared>,
    ) -> bool {
        if self.snapshot().is_some() {
            return false;
        }
        if !self.thumbnails.open {
            if ui.button("Choose a thumbnail from the cut").clicked() {
                self.thumbnail_page(runtime, binding, p.clone(), 0);
                return true;
            }
            return false;
        }
        if ui.button("Back to transcript").clicked() {
            self.thumbnails = State::default();
            return true;
        }
        ui.strong("Thumbnail candidates");
        ui.weak(format!("{} · {}", p.sources().video, &p.video_hash()[..12]))
            .on_hover_text(p.video_hash());
        if let Some(saved) = &self.thumbnails.draft {
            ui.label(format!(
                "Last choice · {} · {}",
                timestamp(saved.time_ms),
                saved.path
            ));
            if !saved.current {
                ui.weak("The source or image changed. Choose a new frame.");
            } else if saved.path != self.sources.thumbnail
                && ui.button("Use saved choice").clicked()
            {
                let p = p.clone();
                let version = saved.version;
                self.job(runtime, binding, move |b, m, r| {
                    let draft = b
                        .thumbnail_draft(m, r, &p)?
                        .filter(|d| d.current && d.version == version)
                        .ok_or_else(|| {
                            anyhow::anyhow!("Thumbnail changed. Refresh the candidates.")
                        })?;
                    Ok(Update::Thumbnails(Change::Use(draft)))
                });
                return true;
            }
        }
        let state = &mut self.thumbnails;
        let start = state.frames.first().map_or(0, |(f, _)| f.cue());
        let mut page = None;
        ui.horizontal_wrapped(|ui| {
            if start > 0 && ui.button("Previous frames").clicked() {
                page = Some(start.saturating_sub(PAGE));
            }
            if start + PAGE < p.transcript().cues().len() && ui.button("Next frames").clicked() {
                page = Some(start + PAGE);
            }
        });
        if let Some(index) = page {
            self.thumbnail_page(runtime, binding, p.clone(), index);
            return true;
        }
        let columns = if ui.available_width() >= 300. {
            PAGE
        } else {
            1
        };
        for (row, frames) in state.frames.chunks(columns).enumerate() {
            ui.columns(columns, |cells| {
                for (col, (frame, texture)) in frames.iter().enumerate() {
                    let ui = &mut cells[col];
                    let i = row * columns + col;
                    let width = ui.available_width().min(200.);
                    let image = egui::Image::new((
                        texture.id(),
                        texture.size_vec2() * (width / texture.size_vec2().x),
                    ));
                    let click = ui
                        .add(image.sense(egui::Sense::click()))
                        .on_hover_text(&p.transcript().cues()[frame.cue()].text)
                        .clicked();
                    let selected = state.selected == Some(i);
                    let choose = ui
                        .selectable_label(selected, timestamp(frame.time_ms()))
                        .clicked();
                    if (choose || click) && !selected {
                        state.selected = Some(i);
                        state.filename = format!(
                            "thumbnail-{}-{}.png",
                            frame.time_ms(),
                            state
                                .draft
                                .as_ref()
                                .map_or(1, |d| d.version.saturating_add(1))
                        );
                    }
                }
            });
        }
        if let Some(i) = state.selected {
            let (frame, texture) = &state.frames[i];
            let width = ui.available_width().min(480.);
            ui.image((
                texture.id(),
                texture.size_vec2() * (width / texture.size_vec2().x),
            ));
            ui.label(&p.transcript().cues()[frame.cue()].text);
            field(
                ui,
                "New project image",
                &mut state.filename,
                "thumbnail.png",
            );
            ui.weak("Creates a new PNG. Your saved release and approvals stay unchanged.");
            if ui.button("Save and use frame").clicked() {
                let p = p.clone();
                let frame = frame.clone();
                let name = state.filename.clone();
                let version = state.draft.as_ref().map_or(0, |d| d.version);
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Thumbnails(Change::Use(
                        b.thumbnail_select(m, r, &p, &frame, &name, version)?,
                    )))
                });
            }
        }
        true
    }
}
