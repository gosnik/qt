use std::{collections::HashMap, sync::Arc};

use skrifa::MetadataProvider as _;
use unicode_segmentation::UnicodeSegmentation;
use vello::{Glyph, Scene, kurbo::Affine, peniko};

#[derive(Default)]
pub(super) struct Fonts {
    emoji: super::emoji::Emoji,
    // Retain the definition alongside the blob so replacing a font invalidates it.
    blobs: HashMap<String, (Arc<egui::FontData>, peniko::FontData)>,
    #[cfg(feature = "vello-timings")]
    emoji_trace: Option<(usize, bool, bool, bool)>,
}

impl Fonts {
    pub(super) fn bytes(&self) -> usize {
        self.emoji.bytes()
            + self
                .blobs
                .values()
                .map(|(face, _)| face.font.len())
                .sum::<usize>()
    }

    pub(super) fn scene(
        &mut self,
        ctx: &egui::Context,
        galley: &egui::Galley,
        origin: egui::Pos2,
        bounds: egui::Rect,
        color: egui::Color32,
    ) -> Result<Scene, &'static str> {
        let scale = ctx.pixels_per_point();
        if !scale.is_finite() || scale <= 0.0 {
            return Err("Invalid display scale");
        }
        let Some(section) = galley.job.sections.first() else {
            return Ok(Scene::new());
        };
        let font_id = &section.format.font_id;
        if galley.job.sections.iter().any(|s| {
            s.format.font_id != *font_id
                || s.format.coords != Default::default()
                || s.format.italics
        }) {
            return Err("Mixed or styled font runs require egui");
        }
        let definitions = ctx.fonts(|fonts| fonts.definitions().clone());
        let names = definitions
            .families
            .get(&font_id.family)
            .ok_or("Unknown font family")?;
        let mut faces = Vec::new();
        for name in names {
            let data = definitions.font_data.get(name).ok_or("Missing font face")?;
            if data.tweak.coords != Default::default() {
                return Err("Variable font coordinates require egui");
            }
            let face = skrifa::FontRef::from_index(data.font.as_ref(), data.index)
                .map_err(|_| "Invalid font face")?;
            // Keep the original definition alive while caching the Vello blob.
            faces.push((name, data, face.charmap()));
        }
        let mut scene = Scene::new();
        #[cfg(feature = "vello-timings")]
        let mut emoji = (0usize, false, false, true);
        #[cfg(feature = "vello-timings")]
        let trace_emoji = std::env::var_os("QT_PREVIEW_EMOJI_PROBE").is_some();
        #[cfg(feature = "vello-timings")]
        let monochrome = std::env::var("QT_PREVIEW_EMOJI_PROBE").as_deref() == Ok("1");
        #[cfg(not(feature = "vello-timings"))]
        let monochrome = false;
        #[cfg(feature = "vello-timings")]
        let mut painted = (0usize, 0usize);
        // Shaping may repeat a cluster's leading character in Glyph::chr.
        // Use the job's original scalars with egui's cursor counts instead.
        let mut source = galley.text().chars();
        for row in &galley.rows {
            let start = source.as_str();
            let count = row.glyphs.len();
            if count > 0 && source.nth(count - 1).is_none() {
                return Err("Inconsistent preview row");
            }
            let text = &start[..start.len() - source.as_str().len()];
            if row.ends_with_newline && source.next() != Some('\n') {
                return Err("Inconsistent preview break");
            }
            let rect = row.rect().translate(origin.to_vec2());
            // Allow a small margin for glyph overhang.
            if !rect.expand(font_id.size).intersects(bounds) {
                continue;
            }
            // egui appends a selection quad after a plain row's glyphs.
            let tail = &row.visuals.mesh.vertices[row.visuals.glyph_vertex_range.end..];
            if let [a, _, _, d] = tail {
                let point = |pos: egui::Pos2| {
                    let p = (origin - bounds.min + row.pos.to_vec2() + pos.to_vec2()) * scale;
                    (f64::from(p.x), f64::from(p.y))
                };
                let rect = vello::kurbo::Rect::from_points(point(a.pos), point(d.pos));
                let [r, g, b, a] = a.color.to_srgba_unmultiplied();
                scene.fill(
                    peniko::Fill::NonZero,
                    Affine::IDENTITY,
                    peniko::Color::from_rgba8(r, g, b, a),
                    None,
                    &rect,
                );
            }
            // Keep text, wrapping and hit testing in the original galley. A joined
            // glyph occupies the union of its source cells, including continuations.
            let candidate =
                |ch: char| matches!(ch, '\u{1f1e6}'..='\u{1f1ff}' | '\u{1f300}'..='\u{1faff}');
            let text = if !monochrome && text.chars().any(candidate) {
                if text.starts_with('\u{200d}') || text.ends_with('\u{200d}') {
                    return Err("Split emoji requires egui");
                }
                text
            } else {
                ""
            };
            let mut clusters = text
                .graphemes(true)
                .scan(0usize, |offset, cluster| {
                    let start = *offset;
                    *offset += cluster.chars().count();
                    Some((start..*offset, cluster))
                })
                .filter(|(_, cluster)| cluster.starts_with(candidate))
                .peekable();
            let mut skip_until = 0;
            for (i, glyph) in row.glyphs.iter().enumerate() {
                if i < skip_until {
                    continue;
                }
                if let Some((range, cluster)) = clusters.next_if(|(range, _)| range.start == i) {
                    let cell = row.glyphs[range.clone()]
                        .iter()
                        .fold(egui::Rect::NOTHING, |r, g| r.union(g.logical_rect()));
                    let delta = origin - bounds.min + row.pos.to_vec2();
                    let pixels = egui::Rect::from_min_max(
                        (cell.min + delta) * scale,
                        (cell.max + delta) * scale,
                    );
                    if pixels.is_positive() && self.emoji.draw(&mut scene, cluster, pixels) {
                        #[cfg(feature = "vello-timings")]
                        {
                            painted.0 += 1;
                            painted.1 += usize::from(cluster.contains('\u{200d}'));
                        }
                        skip_until = range.end;
                        continue;
                    }
                    if range.len() > 1 {
                        return Err("Joined glyph requires egui");
                    }
                }
                if glyph.chr.is_whitespace() {
                    continue;
                }
                let (name, data, id) = faces
                    .iter()
                    .find_map(|(name, data, map)| {
                        map.map(glyph.chr)
                            .filter(|id| id.to_u32() != 0)
                            .map(|id| (*name, *data, id.to_u32()))
                    })
                    .ok_or("Glyph unavailable in configured fonts")?;
                #[cfg(feature = "vello-timings")]
                if trace_emoji && matches!(glyph.chr, '\u{1f30a}' | '\u{1f680}') {
                    emoji.0 += 1;
                    emoji.1 |= glyph.chr == '\u{1f30a}';
                    emoji.2 |= glyph.chr == '\u{1f680}';
                    emoji.3 &= name == "NotoEmoji-Regular";
                }
                let entry = self.blobs.entry(name.clone()).or_insert_with(|| {
                    let blob = peniko::Blob::new(Arc::new(data.font.as_ref().to_vec()));
                    (Arc::clone(data), peniko::FontData::new(blob, data.index))
                });
                if !Arc::ptr_eq(&entry.0, data) {
                    let blob = peniko::Blob::new(Arc::new(data.font.as_ref().to_vec()));
                    *entry = (Arc::clone(data), peniko::FontData::new(blob, data.index));
                }
                let glyph_color = row
                    .visuals
                    .mesh
                    .vertices
                    .get(glyph.first_vertex as usize)
                    .map(|v| v.color)
                    .filter(|c| *c != egui::Color32::PLACEHOLDER)
                    .unwrap_or(color);
                let [r, g, b, a] = glyph_color.to_srgba_unmultiplied();
                let brush = peniko::Color::from_rgba8(r, g, b, a);
                let size = font_id.size * data.tweak.scale;
                let x = (origin.x + row.pos.x + glyph.pos.x - bounds.min.x) * scale;
                let y = (origin.y + row.pos.y + glyph.pos.y - bounds.min.y
                    + size * data.tweak.y_offset_factor
                    + data.tweak.y_offset)
                    * scale;
                scene
                    .draw_glyphs(&entry.1)
                    .font_size(size * scale)
                    .brush(brush)
                    .transform(Affine::IDENTITY)
                    .draw(peniko::Fill::NonZero, std::iter::once(Glyph { id, x, y }));
            }
        }
        #[cfg(feature = "vello-timings")]
        if trace_emoji && emoji.0 > 0 && self.emoji_trace != Some(emoji) {
            eprintln!(
                "qt-vello-emoji face={} count={} wave={} rocket={}",
                if emoji.3 {
                    "NotoEmoji-Regular"
                } else {
                    "other"
                },
                emoji.0,
                emoji.1,
                emoji.2
            );
            self.emoji_trace = Some(emoji);
        }
        if !source.as_str().is_empty() {
            return Err("Incomplete preview rows");
        }
        #[cfg(feature = "vello-timings")]
        if trace_emoji && painted.0 > 0 {
            eprintln!(
                "qt-vello-color face=NotoColorEmoji count={} joined={}",
                painted.0, painted.1
            );
        }
        Ok(scene)
    }
}
