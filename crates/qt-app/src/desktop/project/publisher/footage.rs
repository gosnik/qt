//! The preview is an episode-local draft. Linking a shot never edits a cue.
use super::*;
use qt_runtime::qt_extensions::workbench::publisher::authoring::{Footage, Shot};

pub(super) struct Picker {
    shot: String,
    path: String,
    start: u64,
    end: u64,
    preview: Option<(Footage, egui::TextureHandle)>,
}

impl Picker {
    pub(super) fn for_shot(shot: &Shot, cut: Option<(&str, std::ops::Range<u64>)>) -> Self {
        let (path, range) = shot
            .footage
            .as_ref()
            .map(|f| (f.path.as_str(), f.start_ms..f.end_ms))
            .or(cut)
            .unwrap_or(("", 0..1000));
        Self {
            shot: shot.id.clone(),
            path: path.into(),
            start: range.start,
            end: range.end,
            preview: None,
        }
    }

    pub(super) fn receive(&mut self, ui: &Ui, shot: &str, footage: Footage, frame: &[u8]) {
        if self.shot == shot
            && self.path == footage.path
            && self.start == footage.start_ms
            && self.end == footage.end_ms
        {
            let image = egui::ColorImage::from_rgb([480, 270], frame);
            let texture =
                ui.ctx()
                    .load_texture("Shot preview", image, egui::TextureOptions::LINEAR);
            self.preview = Some((footage, texture));
        }
    }
}

impl Panel {
    pub(super) fn footage_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let plan = &mut self.plan;
        let Some(edit) = &mut plan.footage else {
            return;
        };
        let Some(shot) = plan
            .script
            .beats
            .iter_mut()
            .flat_map(|b| &mut b.shots)
            .find(|s| s.id == edit.shot)
        else {
            plan.footage = None;
            return;
        };
        ui.strong(format!("Shot footage · {}", shot.role));
        if ui.button("Back to script").clicked() {
            plan.footage = None;
            return;
        }
        ui.label("Choose a range from a project video. The end time is excluded.");
        if let Some(link) = &shot.footage {
            ui.label(format!(
                "Linked · {} · {}–{} ms",
                link.path, link.start_ms, link.end_ms
            ));
            if ui.button("Remove range").clicked() {
                shot.footage = None;
                plan.footage = None;
                self.notice =
                    "Range removed from the draft. Save the reviewed script to keep this change."
                        .into();
                return;
            }
        }
        field(ui, "Video file", &mut edit.path, "footage/scene.mp4");
        ui.horizontal_wrapped(|ui| {
            ui.label("Start");
            ui.add(egui::DragValue::new(&mut edit.start).suffix(" ms"));
            ui.label("End");
            ui.add(egui::DragValue::new(&mut edit.end).suffix(" ms"));
        });
        if edit.preview.as_ref().is_some_and(|(f, _)| {
            f.path != edit.path || f.start_ms != edit.start || f.end_ms != edit.end
        }) {
            edit.preview = None;
        }
        if ui
            .add_enabled(
                edit.start < edit.end && !edit.path.trim().is_empty(),
                egui::Button::new("Preview range"),
            )
            .clicked()
        {
            let version = plan.book.version;
            let id = edit.shot.clone();
            let path = edit.path.clone();
            let range = edit.start..edit.end;
            let expected = shot
                .footage
                .as_ref()
                .filter(|f| f.path == path)
                .map(|f| f.hash.clone());
            edit.preview = None;
            self.job(runtime, binding, move |b, m, r| {
                let (footage, frame) = b.preview_footage(m, r, version, &path, range)?;
                anyhow::ensure!(
                    expected.is_none_or(|hash| hash == footage.hash),
                    "Footage changed. Remove the old range before linking the replacement."
                );
                Ok(Update::Footage(id, footage, frame))
            });
            return;
        }
        if let Some((f, texture)) = &edit.preview {
            let w = ui.available_width().min(360.);
            ui.image((texture.id(), egui::vec2(w, w * 9. / 16.)));
            ui.label(format!(
                "First frame · {}–{}",
                authoring::precise(f.start_ms),
                authoring::precise(f.end_ms)
            ));
            ui.collapsing("Video revision", |ui| {
                ui.monospace(&f.hash);
            });
            if ui.button("Use this range").clicked() {
                shot.footage = Some(f.clone());
                plan.footage = None;
                self.notice =
                    "Range linked in the draft. Save the reviewed script to keep it.".into();
            }
        }
    }
}
