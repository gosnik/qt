//! Experimental TextEdit layouter. Keep global glyph and cursor geometry,
//! but never retain drawable meshes across font atlas changes.
use super::*;
use egui::{FontId, Galley, Rect, text::LayoutJob};
use logical::Prepared;
use qt_runtime::qt_index::highlight::{Snapshot, Span};

#[derive(Default)]
pub(super) struct Viewport {
    // Only two recent document sessions. A resize replaces the metrics for
    // that session, so width changes never evict the other document.
    recent: Vec<Metrics>,
    #[cfg(feature = "editor-load-probe")]
    eligibility: Option<(Revision, bool)>,
}

struct Metrics {
    session: Revision,
    layout: (FontId, f32, f32, f32),
    blocks: Vec<Block>,
}

const LINES: usize = 16;

struct Block {
    metrics: Prepared,
    styles: Vec<Span>,
    // A keystroke invalidates the syntax snapshot until the parser returns.
    // Keep just one alternate layout for this exact block of bytes.
    alternate: Option<(Prepared, Vec<Span>)>,
}

impl Block {
    fn new(mut metrics: Prepared, styles: Vec<Span>) -> Self {
        strip_meshes(Arc::make_mut(&mut metrics.galley));
        Self {
            metrics,
            styles,
            alternate: None,
        }
    }

    // Shaping from a soft break changes subpixel placement even with
    // neighbouring words for context. Use the font cache's whole paragraph,
    // but expose drawable rows only in the requested window. Never carry a
    // mesh from a previous pass across a possible atlas rebuild.
    fn window(&self, fresh: &Galley, top: f32, bottom: f32) -> Option<Arc<Galley>> {
        let cached = &self.metrics.galley;
        if fresh.rows.len() != cached.rows.len() || fresh.rect != cached.rect {
            return None;
        }
        let first = cached.rows.partition_point(|r| r.rect().bottom() < top);
        let end = cached.rows.partition_point(|r| r.pos.y <= bottom);
        if first >= end || (first == 0 && end == cached.rows.len()) {
            return None;
        }
        let mut result = (**cached).clone();
        for (row, painted) in result.rows[first..end]
            .iter_mut()
            .zip(&fresh.rows[first..end])
        {
            if row.pos != painted.pos
                || row.size != painted.size
                || row.glyphs.len() != painted.glyphs.len()
                || !row.glyphs.iter().zip(&painted.glyphs).all(|(a, b)| {
                    a.chr == b.chr && a.pos == b.pos && a.advance_width == b.advance_width
                })
            {
                return None;
            }
            row.row = painted.row.clone();
            result.num_indices += row.visuals.mesh.indices.len();
            result.num_vertices += row.visuals.mesh.vertices.len();
            result.mesh_bounds |= row.visuals.mesh_bounds.translate(row.pos.to_vec2());
        }
        Some(Arc::new(result))
    }
}

// epaint shapes each newline-delimited paragraph independently. A change
// of colour at a paragraph boundary cannot split a shaping run. The plain
// layouter also separates RTL scripts, so exclude those from this shortcut.
fn whole_lines(text: &str, spans: &[Span]) -> bool {
    spans.iter().all(|(r, _)| {
        (r.start == 0 || text.as_bytes()[r.start - 1] == b'\n')
            && (r.end == text.len() || text.as_bytes()[r.end] == b'\n')
    })
}

fn strip_meshes(copy: &mut Galley) {
    copy.mesh_bounds = Rect::NOTHING;
    copy.num_indices = 0;
    copy.num_vertices = 0;
    for row in &mut copy.rows {
        let data = Arc::make_mut(&mut row.row);
        data.visuals = Default::default();
        // TextEdit paints a selection even across offscreen rows. Its glyph
        // recolouring must address an empty range in the stripped mesh.
        for glyph in &mut data.glyphs {
            glyph.first_vertex = 0;
        }
    }
}

// Treat EOF as an implicit newline, so even the empty paragraph after a
// trailing newline occupies one byte in the partition. No sentinel is added
// to the editor text. Reuse only whole, exact, newline-aligned blocks.
fn reconcile(blocks: &mut Vec<Block>, text: &str, mut measure: impl FnMut(usize, usize) -> Block) {
    let mut left = 0;
    let mut right = blocks.len();
    let mut start = 0;
    let mut end = text.len() + 1;
    while left < right {
        let old = blocks[left].metrics.galley.text();
        let stop = start + old.len();
        if text.get(start..stop) != Some(old)
            || (stop != text.len() && text.as_bytes()[stop] != b'\n')
        {
            break;
        }
        start = stop + 1;
        left += 1;
    }
    if start == end && left == right {
        return;
    }
    while left < right {
        let old = blocks[right - 1].metrics.galley.text();
        let Some(offset) = end.checked_sub(old.len() + 1) else {
            break;
        };
        if offset < start
            || (offset > 0 && text.as_bytes()[offset - 1] != b'\n')
            || text.get(offset..end - 1) != Some(old)
        {
            break;
        }
        end = offset;
        right -= 1;
    }
    if start == end {
        blocks.drain(left..right);
        return;
    }

    // Repeated Enter at a block boundary must not grow one cache entry per
    // character. Include one neighbour and balance the new chunks.
    if text[start..end - 1]
        .match_indices('\n')
        .nth(LINES / 2 - 1)
        .is_none()
    {
        if right < blocks.len() {
            end += blocks[right].metrics.galley.text().len() + 1;
            right += 1;
        } else if left > 0 {
            left -= 1;
            start -= blocks[left].metrics.galley.text().len() + 1;
        }
    }
    let changed = &text[start..end - 1];
    let lines = changed.matches('\n').count() + 1;
    let stride = lines.div_ceil(lines.div_ceil(LINES));
    let mut from = start;
    let replacements = changed
        .match_indices('\n')
        .skip(stride - 1)
        .step_by(stride)
        .map(|(i, _)| start + i)
        .chain(std::iter::once(end - 1))
        .map(|to| {
            let metrics = measure(from, to);
            from = to + 1;
            metrics
        });
    blocks.splice(left..right, replacements);
}

pub(super) struct View<'a> {
    pub session: Revision,
    pub writing: bool,
    pub visible: Rect,
    pub spans: &'a [Span],
}

// Short blocks fit the ordinary editor. Long unbroken text can span many screens.
pub(super) fn eligible(text: &str) -> bool {
    if text.len() > 512 * 1024 {
        // Bound the retained row count and avoid shaping enormous single
        // paragraphs in both the global layout and the visible ink pass.
        return text.len() <= Snapshot::MAX_BYTES
            && text
                .split('\n')
                .enumerate()
                .all(|(i, line)| i < 32_768 && line.len() <= 8192);
    }
    text.len() >= 8192 || text.match_indices('\n').nth(LINES - 1).is_some()
}

impl Viewport {
    #[cfg(feature = "editor-load-probe")]
    pub fn eligible(&mut self, doc: &Document) -> bool {
        let revision = doc.revision();
        if let Some((cached, value)) = self.eligibility
            && cached == revision
        {
            return value;
        }
        let value = eligible(doc.text());
        self.eligibility = Some((revision, value));
        value
    }

    #[cfg(feature = "editor-load-probe")]
    pub fn forget(&mut self, session: Revision) {
        self.recent.retain(|entry| entry.session != session);
    }

    #[cfg(feature = "editor-load-probe")]
    pub fn source_page(&self, session: Revision, top: f32) -> usize {
        let Some(metrics) = self.recent.iter().find(|entry| entry.session == session) else {
            return 0;
        };
        let mut start = 0;
        let mut y = 0.;
        for block in &metrics.blocks {
            let galley = &block.metrics.galley;
            if y + galley.rect.height() > top {
                let index = galley.cursor_from_pos(egui::vec2(0., top - y)).index.0;
                let local = galley
                    .text()
                    .char_indices()
                    .nth(index)
                    .map_or(galley.text().len(), |(byte, _)| byte);
                return (start + local) / Snapshot::PAGE;
            }
            y += galley.rect.height();
            start += galley.text().len() + 1;
        }
        start.saturating_sub(1) / Snapshot::PAGE
    }

    fn metrics(&mut self, session: Revision, layout: (FontId, f32, f32, f32)) -> &mut Vec<Block> {
        let hit = self
            .recent
            .iter()
            .position(|entry| entry.session == session);
        if let Some(i) = hit {
            self.recent.swap(0, i);
        } else {
            self.recent.truncate(1);
            self.recent.insert(
                0,
                Metrics {
                    session,
                    layout: layout.clone(),
                    blocks: vec![],
                },
            );
        }
        let active = &mut self.recent[0];
        if active.layout != layout {
            active.layout = layout;
            active.blocks.clear();
        }
        &mut active.blocks
    }

    pub fn layout(&mut self, ui: &egui::Ui, text: &str, width: f32, view: View<'_>) -> Prepared {
        let ppp = ui.ctx().pixels_per_point();
        let font = if view.writing {
            egui::FontSelection::Default.resolve(ui.style())
        } else {
            egui::TextStyle::Monospace.resolve(ui.style())
        };
        let line = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
        let blocks = self.metrics(view.session, (font.clone(), width, ppp, line));
        let normal = ui.visuals().widgets.inactive.text_color();
        let plain = |s: &str| {
            let mut job = LayoutJob::simple(s.to_owned(), font.clone(), normal, width);
            job.keep_trailing_whitespace = true;
            job.sections[0].format.line_height = Some(line);
            logical::separate_scripts(&mut job);
            job
        };
        let styles = |start: usize, end: usize| {
            let first = view.spans.partition_point(|(range, _)| range.end <= start);
            view.spans[first..]
                .iter()
                .take_while(move |(r, _)| r.start < end)
                .map(move |(r, role)| {
                    (
                        r.start.saturating_sub(start)..(r.end.min(end) - start),
                        *role,
                    )
                })
        };
        let job = |start: usize, end: usize, styles: &[Span]| {
            let part = &text[start..end];
            if styles.is_empty() {
                plain(part)
            } else {
                syntax::layout_job(ui, part, width, styles)
            }
        };
        let measure = |start, end| {
            let roles: Vec<_> = styles(start, end).collect();
            // The viewport already caches the measured rows. Use the same
            // font atlas as the editor, but avoid also retaining each unseen
            // paragraph's vertices and glyphs in egui's galley cache.
            let job = Arc::new(job(start, end, &roles));
            let galley = ui.fonts_mut(|f| egui::epaint::text::layout(f.fonts, ppp, job));
            Block::new(Prepared::from(Arc::new(galley)), roles)
        };
        reconcile(blocks, text, measure);
        let mut chunks = Vec::with_capacity(blocks.len());
        let mut start = 0;
        let mut y = 0.;
        let mut runs = Vec::new();
        let mut offset = 0;
        for entry in blocks {
            let end = start + entry.metrics.galley.text().len();
            // New syntax sections can change shaping boundaries even when
            // the bytes did not change. Refresh offscreen heights as well.
            if !styles(start, end).eq(entry.styles.iter().cloned()) {
                let part = &text[start..end];
                let next: Vec<_> = styles(start, end).collect();
                if !view.writing
                    && whole_lines(part, &entry.styles)
                    && whole_lines(part, &next)
                    && !part.chars().any(logical::rtl_script)
                {
                    entry.styles = next;
                    entry.alternate = None;
                } else if let Some((metrics, roles)) = &mut entry.alternate
                    && next == *roles
                {
                    std::mem::swap(&mut entry.metrics, metrics);
                    std::mem::swap(&mut entry.styles, roles);
                } else {
                    let old = std::mem::replace(entry, measure(start, end));
                    entry.alternate = Some((old.metrics, old.styles));
                }
            }
            // During an edit the parser may temporarily have no spans. Keep
            // the previous styles then, but once the next page arrives drop
            // the styled copies of blocks that have left its window.
            if !view.spans.is_empty() && entry.styles.is_empty() {
                entry.alternate = None;
            }
            let cached = &entry.metrics;
            let visible = y <= view.visible.bottom() + line * 2.
                && y + cached.galley.rect.height() >= view.visible.top() - line * 2.;
            // Always shape fresh visible ink, including any new syntax roles.
            // Offscreen rows already have corrected cells and local ranges.
            let current = visible.then(|| {
                let job = job(start, end, &entry.styles);
                let mut fresh = Prepared::from(ui.fonts_mut(|f| f.layout_job(job)));
                if let Some(window) = entry.window(
                    &fresh.galley,
                    view.visible.top() - y - line * 2.,
                    view.visible.bottom() - y + line * 2.,
                ) {
                    fresh.galley = window;
                }
                fresh
            });
            let block = current.as_ref().unwrap_or(cached);
            runs.extend(block.runs.iter().map(|r| offset + r.start..offset + r.end));
            // concat inserts one newline between blocks. Count widget cells,
            // not UTF-8 bytes or glyphs before logical repair.
            offset += block.galley.end().index.0 + 1;
            y += block.galley.rect.height();
            chunks.push(block.galley.clone());
            start = end + 1;
        }
        let galley = if chunks.len() == 1 {
            chunks.pop().unwrap()
        } else {
            Arc::new(Galley::concat(Arc::new(plain(text)), &chunks, ppp))
        };
        Prepared {
            galley,
            runs,
            source: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests;
