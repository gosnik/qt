//! Small, deliberately bounded colour-emoji provider for the preview renderer.
//!
//! The font is intentionally a fixed system asset: preview rendering must not
//! turn arbitrary project data into a font read (or an unbounded cache).
use skrifa::MetadataProvider as _;
use std::collections::HashMap;
use std::{
    io::Read,
    sync::{Arc, OnceLock},
};

use egui::Rect;
use vello::{Scene, kurbo::Affine, peniko};

const FONT: &str = "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf";
const MAX_ENTRIES: usize = 32;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Emoji {
    face: OnceLock<Option<Vec<u8>>>,
    cache: HashMap<String, peniko::ImageData>,
    bytes: usize,
}

impl Emoji {
    pub(super) fn bytes(&self) -> usize {
        self.face
            .get()
            .and_then(Option::as_ref)
            .map_or(0, |f| f.len())
            + self.bytes
    }

    pub(super) fn draw(&mut self, scene: &mut Scene, cluster: &str, rect: Rect) -> bool {
        if cluster.len() > 128 || !rect.is_positive() {
            return false;
        }
        if !self.cache.contains_key(cluster) {
            if self.cache.len() >= MAX_ENTRIES {
                return false;
            }
            let Some(face) = self.face.get_or_init(load_face) else {
                return false;
            };
            let Some(image) = bitmap(face, cluster) else {
                return false;
            };
            if self.bytes + image.data.len() > MAX_BYTES {
                return false;
            }
            self.bytes += image.data.len();
            self.cache.insert(cluster.to_owned(), image);
        }
        let Some(image) = self.cache.get(cluster) else {
            return false;
        };
        let scale = (rect.width() as f64 / image.width as f64)
            .min(rect.height() as f64 / image.height as f64);
        let x = rect.left() as f64 + (rect.width() as f64 - image.width as f64 * scale) / 2.0;
        let y = rect.top() as f64 + (rect.height() as f64 - image.height as f64 * scale) / 2.0;
        scene.draw_image(image, Affine::translate((x, y)) * Affine::scale(scale));
        true
    }
}

fn load_face() -> Option<Vec<u8>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    const LIMIT: u64 = 24 * 1024 * 1024;
    let file = std::fs::File::open(FONT).ok()?;
    let size = file.metadata().ok()?.len();
    if size > LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn bitmap(bytes: &[u8], cluster: &str) -> Option<peniko::ImageData> {
    let font = skrifa::FontRef::from_index(bytes, 0).ok()?;
    let mut buf = harfrust::UnicodeBuffer::new();
    buf.push_str(cluster);
    buf.guess_segment_properties();
    let data = harfrust::ShaperData::new(&font);
    let run = data
        .shaper(&font)
        .build()
        .shape(buf, harfrust::ShapeOptions::new());
    let [info] = run.glyph_infos() else {
        return None;
    };
    if info.glyph_id == 0 {
        return None;
    }
    let id = skrifa::GlyphId::new(info.glyph_id);
    let glyph = font
        .bitmap_strikes()
        .iter()
        .find_map(|strike| strike.get(id))?;
    let skrifa::bitmap::BitmapData::Png(png) = glyph.data else {
        return None;
    };
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(MAX_BYTES as u64);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Some(peniko::ImageData {
        data: peniko::Blob::new(Arc::new(rgba.into_raw())),
        format: peniko::ImageFormat::Rgba8,
        alpha_type: peniko::ImageAlphaType::Alpha,
        width,
        height,
    })
}
