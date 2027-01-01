//! A package grants placement, never access to the editor or the filesystem.
mod obj;
use crate::{
    files::Files,
    viewport::{Scene, Viewport},
};
use bevy::prelude::Mesh;
use qt_core::documents::Revision;
use qt_runtime::Runtime;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub(super) struct Pose {
    path: Option<PathBuf>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            path: None,
            yaw: 0.58,
            pitch: 0.37,
            zoom: 1.,
        }
    }
}

type Parsed = Result<Arc<Mesh>, String>;
#[derive(Default, Serialize, Deserialize)]
pub struct Preview {
    pub(super) pose: Pose,
    #[serde(skip)]
    pending: Option<(Revision, async_channel::Receiver<Parsed>)>,
    #[serde(skip)]
    loaded: Option<(Revision, Parsed)>,
}

fn is_obj(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"))
}

impl Preview {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        runtime: &Runtime,
        viewport: &mut Viewport,
    ) {
        let docs = files.open_documents();
        if self.pose.path.is_none() {
            self.pose.path = files.selected_path().filter(|p| is_obj(p)).or_else(|| {
                docs.iter()
                    .find(|doc| is_obj(doc.path()))
                    .map(|doc| doc.path().to_owned())
            });
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("asset-source")
                .selected_text(
                    self.pose
                        .path
                        .as_deref()
                        .and_then(Path::file_name)
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Choose OBJ".into()),
                )
                .show_ui(ui, |ui| {
                    for doc in docs.iter().filter(|doc| is_obj(doc.path())) {
                        if ui
                            .selectable_label(
                                self.pose.path.as_deref() == Some(doc.path()),
                                doc.path().display().to_string(),
                            )
                            .clicked()
                        {
                            self.pose = Pose {
                                path: Some(doc.path().to_owned()),
                                ..Default::default()
                            };
                        }
                    }
                });
            if ui.button("Fit").clicked() {
                self.pose.zoom = 1.;
            }
            if ui.button("Reset").clicked() {
                self.pose = Pose {
                    path: self.pose.path.take(),
                    ..Default::default()
                };
            }
        });
        let Some(doc) = self
            .pose
            .path
            .as_deref()
            .filter(|p| is_obj(p))
            .and_then(|p| docs.get(p))
        else {
            self.loaded = None;
            ui.weak("Open a Wavefront .obj file in Explorer, then choose it here.");
            return;
        };
        let revision = doc.revision();
        if self.loaded.as_ref().is_some_and(|(id, _)| *id != revision) {
            self.loaded = None;
        }
        if let Some((id, rx)) = &self.pending {
            let result = match rx.try_recv() {
                Ok(mesh) => Some(mesh),
                Err(async_channel::TryRecvError::Closed) => Some(Err("Mesh worker stopped".into())),
                Err(_) => None,
            };
            if let Some(result) = result {
                if *id == revision {
                    self.loaded = Some((*id, result));
                }
                self.pending = None;
            }
        }
        if doc.text().len() > obj::MAX_BYTES {
            ui.weak("OBJ exceeds the 4 MiB preview limit.");
            return;
        }
        if self.loaded.is_none() && self.pending.is_none() {
            let source = doc.text().to_owned();
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some((revision, rx));
            let ctx = ui.ctx().clone();
            runtime.engine().spawn(async move {
                let result = tokio::task::spawn_blocking(move || obj::parse(&source).map(Arc::new))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|v| v.map_err(|e| format!("{e:#}")));
                if tx.try_send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        let mesh = match &self.loaded {
            None => {
                ui.weak("Reading geometry…");
                return;
            }
            Some((_, Err(err))) => {
                ui.colored_label(ui.visuals().warn_fg_color, err);
                return;
            }
            Some((_, Ok(mesh))) => mesh,
        };
        let count = mesh.count_vertices() / 3;
        ui.weak(format!(
            "{count} triangle{}{} · Drag to orbit · Scroll to zoom",
            if count == 1 { "" } else { "s" },
            if doc.dirty() { " · Unsaved" } else { "" }
        ));
        let size = ui.available_size();
        if size.min_elem() < 16. {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::drag());
        if response.dragged() {
            let delta = response.drag_delta();
            self.pose.yaw = (self.pose.yaw - delta.x * 0.012).rem_euclid(std::f32::consts::TAU);
            self.pose.pitch += delta.y * 0.012;
        }
        if response.hovered() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            self.pose.zoom *= (delta * 0.004).exp();
        }
        self.pose.pitch = self.pose.pitch.clamp(-1.54, 1.54);
        self.pose.zoom = self.pose.zoom.clamp(0.2, 3.);
        let scene = Scene::new(
            ui.id().with("mesh-preview"),
            size,
            ui.ctx().pixels_per_point(),
            ui.visuals().extreme_bg_color,
        )
        .model(mesh.clone(), self.pose.yaw, self.pose.pitch, self.pose.zoom);
        viewport.present(scene, ui.painter(), rect);
        response.on_hover_cursor(egui::CursorIcon::Grab);
    }
}
