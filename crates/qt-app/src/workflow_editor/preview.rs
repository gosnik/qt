//! Inspect retained workflow artifacts without loading external GLB resources.
mod mesh;

use std::{
    io::{Cursor, Read as _},
    sync::Arc,
};

use bevy::prelude::Mesh;
use egui::{ColorImage, TextureHandle};
use qt_core::workflow::{AssetRef, WorkflowStore, WorkflowValue, providers::supra};

use super::*;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Image,
    Mesh,
    Observations,
}

impl Kind {
    pub(super) fn of(kind: &str, format: &str) -> Option<Self> {
        match (kind, format) {
            ("image", _) => Some(Self::Image),
            ("mesh", "model/gltf-binary") => Some(Self::Mesh),
            ("aligned_materials", supra::BUNDLE_MIME) => Some(Self::Observations),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Image => "Preview image",
            Self::Mesh => "Preview mesh",
            Self::Observations => "Preview observations",
        }
    }
}

pub(super) struct Loaded {
    geometry: Option<Arc<Mesh>>,
    maps: Vec<(String, ColorImage)>,
    materials: Vec<String>,
}

pub(super) struct Preview {
    hash: String,
    geometry: Option<Arc<Mesh>>,
    maps: Vec<(String, TextureHandle)>,
    materials: Vec<String>,
    selected: usize,
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Preview {
    pub(super) fn new(ctx: &EguiContext, hash: String, loaded: Loaded) -> Self {
        let maps = loaded
            .maps
            .into_iter()
            .enumerate()
            .map(|(i, (label, image))| {
                let handle = ctx.load_texture(
                    format!("workflow-{hash}-{i}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                (label, handle)
            })
            .collect();
        Self {
            hash,
            geometry: loaded.geometry,
            maps,
            materials: loaded.materials,
            selected: 0,
            yaw: 0.60,
            pitch: 0.35,
            zoom: 1.0,
        }
    }

    fn ui(&mut self, ui: &mut Ui, viewport: &mut crate::viewport::Viewport) {
        if let Some(geometry) = &self.geometry {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("{} triangles", geometry.count_vertices() / 3));
                if ui.small_button("−").on_hover_text("Zoom out").clicked() {
                    self.zoom /= 1.2;
                }
                if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                    self.zoom *= 1.2;
                }
                if ui.small_button("Fit").clicked() {
                    self.zoom = 1.0;
                }
                self.zoom = self.zoom.clamp(0.25, 3.0);
            });
            let size = vec2(ui.available_width().clamp(16.0, 420.0), 190.0);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::drag());
            if response.dragged() {
                let delta = ui.input(|input| input.pointer.delta());
                self.yaw = (self.yaw - delta.x * 0.012).rem_euclid(std::f32::consts::TAU);
                self.pitch = (self.pitch + delta.y * 0.012).clamp(-1.54, 1.54);
                viewport.request_rate(60);
            }
            if rect.intersects(ui.clip_rect()) {
                let scene = crate::viewport::Scene::new(
                    ui.id().with(("workflow-mesh", &self.hash)),
                    size,
                    ui.ctx().pixels_per_point(),
                    ui.visuals().extreme_bg_color,
                )
                .model(geometry.clone(), self.yaw, self.pitch, self.zoom);
                viewport.present(scene, ui.painter(), rect);
            }
            response
                .on_hover_text("Drag to orbit")
                .on_hover_cursor(egui::CursorIcon::Grab);
        }
        for material in &self.materials {
            ui.weak(material);
        }
        if self.maps.len() > 1 {
            egui::ComboBox::from_id_salt(("workflow-channel", &self.hash))
                .selected_text(&self.maps[self.selected].0)
                .show_ui(ui, |ui| {
                    for (id, (label, _)) in self.maps.iter().enumerate() {
                        ui.selectable_value(&mut self.selected, id, label);
                    }
                });
        }
        if let Some((_, texture)) = self.maps.get(self.selected) {
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x).min(1.0);
            ui.image((texture.id(), size * scale));
        }
    }
}

impl Project {
    pub(super) fn artifact_preview(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
        value: &WorkflowValue,
    ) {
        let WorkflowValue::Artifact {
            asset,
            kind,
            format,
            ..
        } = value
        else {
            return;
        };
        let Some(kind) = Kind::of(kind, format) else {
            return;
        };
        if let Some(preview) = &mut self.preview
            && preview.hash == asset.hash()
        {
            preview.ui(ui, viewport);
        } else if ui.button(kind.label()).clicked()
            && let Some(store) = self.store.clone()
        {
            let asset = asset.clone();
            self.background(ui.ctx(), engine, move || {
                let loaded = load(&store, &asset, kind)?;
                Ok(Update::Preview(asset.hash().into(), loaded))
            });
        }
    }
}

fn load(store: &WorkflowStore, asset: &AssetRef, kind: Kind) -> Result<Loaded> {
    let max_mib = match kind {
        Kind::Image => 32,
        Kind::Mesh => 256,
        Kind::Observations => 64,
    };
    ensure!(
        asset.len() <= max_mib * 1024 * 1024,
        "Asset exceeds the {max_mib} MiB preview limit"
    );
    let mut bytes = Vec::new();
    store.copy_asset(asset, &mut bytes)?;
    match kind {
        Kind::Image => Ok(Loaded {
            geometry: None,
            maps: vec![("Image".into(), rgba(&decode(&bytes)?))],
            materials: vec![],
        }),
        Kind::Mesh => mesh::load(&bytes),
        Kind::Observations => observations(bytes),
    }
}

fn decode(bytes: &[u8]) -> Result<image::RgbaImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(300 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.thumbnail(680, 550).into_rgba8())
}

fn rgba(image: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image)
}

fn component(image: &image::RgbaImage, channel: usize) -> ColorImage {
    let samples = image
        .pixels()
        .map(|pixel| pixel[channel])
        .collect::<Vec<_>>();
    ColorImage::from_gray([image.width() as usize, image.height() as usize], &samples)
}

fn observations(bytes: Vec<u8>) -> Result<Loaded> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).context("Invalid observation archive")?;
    let mut read = |name| -> Result<image::RgbaImage> {
        let mut file = archive
            .by_name(name)
            .with_context(|| format!("Missing {name}"))?;
        ensure!(
            file.compression() == zip::CompressionMethod::Stored && file.size() <= 32 * 1024 * 1024,
            "Observation image exceeds preview limits"
        );
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        decode(&bytes)
    };
    let condition = read("condition_rgba.png")?;
    let albedo = read("albedo.png")?;
    let mra = read("mra.png")?;
    Ok(Loaded {
        geometry: None,
        materials: vec![],
        maps: vec![
            ("Albedo".into(), rgba(&albedo)),
            ("Foreground observation".into(), rgba(&condition)),
            ("Metallic".into(), component(&mra, 0)),
            ("Roughness".into(), component(&mra, 1)),
            ("Reference alpha".into(), component(&mra, 2)),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn observation_preview_uses_reference_map_channel_order() {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([33, 76, 149, 255]));
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let settings =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["condition_rgba.png", "albedo.png", "mra.png"] {
            archive.start_file(name, settings).unwrap();
            archive.write_all(png.get_ref()).unwrap();
        }
        let preview = observations(archive.finish().unwrap().into_inner()).unwrap();
        for (channel, intensity) in [
            ("Metallic", 33),
            ("Roughness", 76),
            ("Reference alpha", 149),
        ] {
            let (_, image) = preview
                .maps
                .iter()
                .find(|(label, _)| label == channel)
                .unwrap();
            assert_eq!(image.pixels[0], Color32::from_gray(intensity));
        }
    }
}
