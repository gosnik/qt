//! egui 0.36 counts glyph entries for cursor offsets and exports their
//! characters to AccessKit. A descending shaping cluster can append spurious
//! zero-width continuations. Keep the font's mesh, but restore the document's
//! logical characters before TextEdit handles navigation and selection.
mod access;
use super::*;
use egui::{
    Galley,
    text::{CCursor, CCursorRange, LayoutJob},
};
use std::{ops::Range, sync::Weak};

pub(super) fn plain(
    ui: &egui::Ui,
    text: &dyn egui::TextBuffer,
    width: f32,
    writing: bool,
) -> Arc<Galley> {
    let font = if writing {
        egui::FontSelection::Default.resolve(ui.style())
    } else {
        egui::TextStyle::Monospace.resolve(ui.style())
    };
    let ink = ui
        .visuals()
        .override_text_color
        .unwrap_or_else(|| ui.visuals().widgets.inactive.text_color());
    let line = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
    let mut job = LayoutJob::simple(text.as_str().to_owned(), font, ink, width);
    job.keep_trailing_whitespace = true;
    job.sections[0].format.line_height = Some(line);
    separate_scripts(&mut job);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A serif face can cover both Latin and Hebrew. Shaping the combined
/// stretch as a single RTL run reverses inserted Latin letters as well as
/// duplicating cluster continuations. Restrict the shaping run to the
/// script without changing the font, paragraph or source byte ranges.
pub(super) fn separate_scripts(job: &mut LayoutJob) {
    if job.text.is_ascii() {
        return;
    }
    let mut chars = job.text.char_indices();
    let Some((_, first)) = chars.next() else {
        return;
    };
    let mut rtl = rtl_script(first);
    for (offset, ch) in chars {
        if rtl_script(ch) != rtl {
            let section = job.sections.last_mut().expect("single-format text");
            let mut tail = section.clone();
            section.byte_range.end = egui::text::ByteIndex(offset);
            tail.byte_range.start = egui::text::ByteIndex(offset);
            job.sections.push(tail);
            rtl = !rtl;
        }
    }
}

pub(super) fn rtl_script(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Logical cells and their source-relative direction ranges travel together.
/// A viewport block may discard its mesh without losing this mapping.
pub(super) struct Prepared {
    pub(super) galley: Arc<Galley>,
    pub(super) runs: Vec<Range<usize>>,
    pub(super) source: Weak<Galley>,
}

impl From<Arc<Galley>> for Prepared {
    fn from(galley: Arc<Galley>) -> Self {
        Self::repair(galley, None)
    }
}

type PreviousLayout<'a> = (Arc<Galley>, &'a Arc<Galley>, &'a [Range<usize>]);

impl Prepared {
    pub(super) fn document(ui: &egui::Ui, id: egui::Id, galley: Arc<Galley>) -> Self {
        // Only the most recent focused editor can supply a previous layout.
        // A weak reference never keeps the font cache or its atlas alive.
        let previous = ui
            .data(|d| d.get_temp::<Navigation>(NAVIGATION))
            .filter(|(owner, _, _)| *owner == id);
        let prior = previous.as_ref().and_then(|(_, _, g)| {
            Some((g.source.upgrade()?, g.clean.as_ref()?, g.runs.as_slice()))
        });
        Self::repair(galley, prior)
    }

    fn repair(mut galley: Arc<Galley>, previous: Option<PreviousLayout<'_>>) -> Self {
        let mut runs = Vec::new();
        if galley.elided || galley.text().is_ascii() {
            return Self {
                galley,
                runs,
                source: Weak::new(),
            };
        }
        let source = Arc::downgrade(&galley);
        if let Some((raw, clean, words)) = &previous
            && Arc::ptr_eq(&galley, raw)
        {
            return Self {
                galley: (*clean).clone(),
                runs: words.to_vec(),
                source,
            };
        }
        let mut prior_offset = 0;
        let job = galley.job.clone();
        let mut first = 0;
        let mut next = 0;
        for line in job.text.split('\n') {
            if first >= galley.rows.len() {
                break;
            }
            let count = galley.rows[first..]
                .iter()
                .position(|row| row.ends_with_newline)
                .map_or(galley.rows.len() - first, |i| i + 1);
            let range = first..first + count;
            first += count;
            let mut offset = next;
            // epaint shares unchanged paragraph rows across text revisions.
            // Require every original row, including wraps, to be identical.
            // Reuse only the row data. Keep the current vertical placement.
            if let Some((raw, clean, words)) = &previous
                && let Some(old_rows) = raw.rows.get(range.clone())
            {
                let old_start = prior_offset;
                let corrected = &clean.rows[range.clone()];
                prior_offset += corrected
                    .iter()
                    .map(|r| r.char_count_including_newline().0)
                    .sum::<usize>();
                if (range.start == 0 || raw.rows[range.start - 1].ends_with_newline)
                    && old_rows
                        .iter()
                        .zip(&galley.rows[range.clone()])
                        .all(|(old, new)| {
                            old.ends_with_newline == new.ends_with_newline
                                && Arc::ptr_eq(&old.row, &new.row)
                        })
                {
                    let lo = words.partition_point(|r| r.start < old_start);
                    let hi = words.partition_point(|r| r.start < prior_offset);
                    runs.extend(
                        words[lo..hi]
                            .iter()
                            .map(|r| (next + (r.start - old_start))..(next + (r.end - old_start))),
                    );
                    for (new, old) in Arc::make_mut(&mut galley).rows[range]
                        .iter_mut()
                        .zip(corrected)
                    {
                        new.row = old.row.clone();
                    }
                    next += prior_offset - old_start;
                    continue;
                }
            }
            // Count the actual widget cells even when an earlier paragraph
            // was too ambiguous to repair.
            next += galley.rows[range.clone()]
                .iter()
                .map(|r| r.glyphs.len())
                .sum::<usize>()
                + 1;
            if line.is_ascii() || !line.chars().any(rtl_script) {
                continue;
            }
            let glyphs = galley.rows[range.clone()]
                .iter()
                .flat_map(|row| &row.glyphs);
            if glyphs.clone().map(|g| g.chr).eq(line.chars()) {
                continue;
            }
            let Some(mut extra) = glyphs.clone().count().checked_sub(line.chars().count()) else {
                continue;
            };
            // Never discard an inked glyph or a character with a real advance.
            // Exclude unrelated continuations (emoji sequences, combining marks).
            let redundant = |g: &egui::epaint::text::Glyph| {
                g.advance_width == 0.0
                    && g.uv_rect.is_nothing()
                    && g.chr.is_alphabetic()
                    && rtl_script(g.chr)
            };
            if glyphs.filter(|g| redundant(g)).count() < extra {
                continue;
            }
            next -= extra;
            let mut chars = line.chars();
            let mut visual = Vec::new();
            for (row_index, row) in Arc::make_mut(&mut galley).rows[range]
                .iter_mut()
                .enumerate()
            {
                let glyphs = &mut Arc::make_mut(&mut row.row).glyphs;
                glyphs.retain(|g| {
                    if extra > 0 && redundant(g) {
                        extra -= 1;
                        return false;
                    }
                    true
                });
                visual.clear();
                for g in glyphs.iter_mut() {
                    visual.push(g.chr);
                    if let Some(c) = chars.next() {
                        g.chr = c;
                    }
                }
                // Require an exact reversal with a distinct cell per letter.
                // Ligatures, marks and mixed-font partial reversals stay native.
                let mut i = 0;
                while i < glyphs.len() {
                    if !rtl_script(glyphs[i].chr) {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < glyphs.len() && rtl_script(glyphs[i].chr) {
                        i += 1;
                    }
                    let word = &glyphs[start..i];
                    // Wrap boundaries have two caret affinities. Never move
                    // a cursor across rows based on an x coordinate alone.
                    if !(start == 0 && row_index > 0 || i == glyphs.len() && row_index + 1 < count)
                        && word.len() > 1
                        && word.iter().all(|g| {
                            g.chr.is_alphabetic() && g.advance_width > 0. && !g.uv_rect.is_nothing()
                        })
                        && word
                            .iter()
                            .map(|g| g.chr)
                            .rev()
                            .eq(visual[start..i].iter().copied())
                        && word
                            .iter()
                            .map(|g| g.chr)
                            .ne(visual[start..i].iter().copied())
                    {
                        runs.push(offset + start..offset + i);
                    }
                }
                offset += glyphs.len();
            }
        }
        Self {
            galley,
            runs,
            source,
        }
    }
}

/// Logical offsets are the only positions stored in TextEdit, AccessKit and
/// the document. Keep the shaped row order for hit testing and painting.
#[derive(Default)]
pub(super) struct Geometry {
    runs: Vec<Range<usize>>,
    clean: Option<Arc<Galley>>,
    source: Weak<Galley>,
}

type Navigation = (egui::Id, u64, Arc<Geometry>);
const NAVIGATION: egui::Id = egui::Id::NULL;

impl Geometry {
    // Navigate the last painted rows, before TextEdit processes a following
    // insertion. Keep only the focused editor and reject stale text or focus.
    pub(super) fn remember(self, ui: &egui::Ui, id: egui::Id) {
        if ui.memory(|m| m.has_focus(id)) {
            let frame = ui.ctx().cumulative_frame_nr();
            ui.data_mut(|d| {
                if self.clean.is_some() {
                    d.insert_temp(NAVIGATION, (id, frame, Arc::new(self)));
                } else {
                    d.remove::<Navigation>(NAVIGATION);
                }
            });
        }
    }

    #[cfg(all(test, feature = "editor-load-probe"))]
    pub(super) fn painted_run_count(ctx: &egui::Context) -> usize {
        ctx.data(|d| {
            d.get_temp::<Navigation>(NAVIGATION)
                .map_or(0, |(_, _, g)| g.runs.len())
        })
    }

    pub(super) fn navigate(ui: &egui::Ui, id: egui::Id, text: &str) -> bool {
        use egui::{Event, Key, TextEdit};
        if !ui.memory(|m| m.has_focus(id))
            || !ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        Event::Key {
                            key: Key::ArrowLeft | Key::ArrowRight,
                            pressed: true,
                            ..
                        }
                    )
                })
            })
        {
            return false;
        }
        let Some((owner, frame, geometry)) = ui.data(|d| d.get_temp::<Navigation>(NAVIGATION))
        else {
            return false;
        };
        let Some(galley) = &geometry.clean else {
            return false;
        };
        if owner != id || frame + 1 < ui.ctx().cumulative_frame_nr() || galley.text() != text {
            return false;
        }
        let Some(mut state) = TextEdit::load_state(ui.ctx(), id) else {
            return false;
        };
        let Some(mut range) = state.cursor.range(galley) else {
            return false;
        };
        let os = ui.os();
        let mut native = range;
        let affinity = id.with("shift-direction");
        let mut reverse = ui
            .data(|d| d.get_temp::<(CCursorRange, bool)>(affinity))
            .filter(|(previous, _)| *previous == range && !range.is_empty())
            .map(|(_, reversed)| reversed);
        let mut handled = Vec::new();
        ui.input(|input| {
            for (index, event) in input.events.iter().enumerate() {
                match event {
                    Event::Key {
                        key: key @ (Key::ArrowLeft | Key::ArrowRight),
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.is_none() || *modifiers == egui::Modifiers::SHIFT => {
                        if modifiers.shift {
                            // A visual step across a run boundary can skip a
                            // whole word in the source. Choose direction on
                            // the first step and keep it until the selection
                            // collapses, so each key changes just one cell.
                            let opposite = if *key == Key::ArrowLeft {
                                Key::ArrowRight
                            } else {
                                Key::ArrowLeft
                            };
                            let invert = *reverse.get_or_insert_with(|| {
                                let mut next = range;
                                next.on_key_press(os, galley, modifiers, opposite);
                                next.primary.index != range.primary.index
                                    && geometry.within_word(range, next.primary)
                            });
                            range.on_key_press(
                                os,
                                galley,
                                modifiers,
                                if invert { opposite } else { *key },
                            );
                            if range.is_empty() {
                                reverse = None;
                            }
                        } else {
                            reverse = None;
                            range.primary = geometry.mirror(range.primary, None);
                            range.secondary = geometry.mirror(range.secondary, None);
                            range.on_key_press(os, galley, modifiers, *key);
                            range.primary = geometry.mirror(range.primary, None);
                            range.secondary = geometry.mirror(range.secondary, None);
                        }
                        native.on_key_press(os, galley, modifiers, *key);
                        handled.push(index);
                    }
                    Event::Key { pressed: true, .. }
                    | Event::Text(_)
                    | Event::Ime(_)
                    | Event::Paste(_)
                    | Event::Copy
                    | Event::Cut
                    | Event::AccessKitActionRequest(_) => break,
                    _ => {}
                }
            }
        });
        ui.data_mut(|d| {
            if let Some(reversed) = reverse {
                d.insert_temp(affinity, (range, reversed));
            } else {
                d.remove::<(CCursorRange, bool)>(affinity);
            }
        });
        if range == native {
            return false;
        }
        ui.input_mut(|input| {
            let mut handled = handled.into_iter().peekable();
            let mut index = 0;
            input.events.retain(|_| {
                let keep = handled.next_if_eq(&index).is_none();
                index += 1;
                keep
            });
        });
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), id);
        true
    }

    fn within_word(&self, before: CCursorRange, after: CCursor) -> bool {
        let i = before.primary.index.0;
        let n = self.runs.partition_point(|r| r.end < i);
        self.runs.get(n).is_some_and(|r| {
            let cells = r.start..=r.end;
            cells.contains(&i)
                && cells.contains(&before.secondary.index.0)
                && cells.contains(&after.index.0)
        })
    }

    pub(super) fn attach(&mut self, prepared: Prepared) -> Arc<Galley> {
        self.source = prepared.source;
        self.runs = prepared.runs;
        self.clean = (!self.runs.is_empty()).then(|| prepared.galley.clone());
        prepared.galley
    }

    fn mirror(&self, mut cursor: CCursor, hit_x: Option<f32>) -> CCursor {
        let i = cursor.index.0;
        let n = self.runs.partition_point(|r| r.end < i);
        if let Some(r) = self.runs.get(n)
            && r.start <= i
        {
            if let Some(x) = hit_x {
                let g = self.clean.as_ref().unwrap();
                if x < g.pos_from_cursor(CCursor::new(r.start)).left()
                    || x > g.pos_from_cursor(CCursor::new(r.end)).left()
                {
                    return cursor;
                }
            }
            cursor.index = (r.start + (r.end - i)).into();
        }
        cursor
    }

    // A logical selection crossing a direction boundary may have several
    // separate visual spans. Whole reversed runs do not need splitting.
    fn spans(&self, selected: Range<usize>) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        if selected.is_empty() {
            return spans;
        }
        let mut start = selected.start;
        let first = self.runs.partition_point(|r| r.end <= selected.start);
        let end = self.runs.partition_point(|r| r.start < selected.end);
        // Only the runs at the two endpoints can be partially covered.
        for index in [Some(first), end.checked_sub(1).filter(|&n| n > first)]
            .into_iter()
            .flatten()
        {
            let Some(run) = self.runs.get(index) else {
                continue;
            };
            let a = selected.start.max(run.start);
            let b = selected.end.min(run.end);
            if a >= b || (a == run.start && b == run.end) {
                continue;
            }
            if start < a {
                spans.push(start..a);
            }
            spans.push(run.start + (run.end - b)..run.start + (run.end - a));
            start = b;
        }
        if start < selected.end {
            spans.push(start..selected.end);
        }
        spans
    }

    pub(super) fn correct(&self, ui: &egui::Ui, out: &mut egui::text_edit::TextEditOutput) {
        use egui::{Shape, layers::ShapeIdx, text_selection::visuals::paint_text_selection};
        let response = &out.response.response;
        // Without focus TextEdit omits its selection. AT-SPI may already
        // query this tree while focus is moving into the document.
        if (self.clean.is_some() || out.cursor_range.is_none())
            && ui
                .ctx()
                .accesskit_node_builder(response.id, |_| ())
                .is_some()
        {
            let caret = out.cursor_range.is_none().then(|| {
                out.state
                    .cursor
                    .char_range()
                    .map_or_else(|| out.galley.end().index.0, |range| range.primary.index.0)
            });
            ui.ctx()
                .plugin_or_default::<access::Directions>()
                .lock()
                .editors
                .insert(response.id.accesskit_id(), (self.runs.clone(), caret));
        }
        let Some(clean) = &self.clean else {
            return;
        };
        if !response.has_focus() {
            return;
        }
        // TextEditOutput.cursor_range can still be the pre-pointer value.
        let Some(native) = out.state.cursor.range(clean) else {
            return;
        };
        let mut logical = native;
        if let Some(pos) = response.interact_pointer_pos() {
            let local = pos - out.galley_pos;
            let hit = clean.cursor_from_pos(local);
            let mapped = self.mirror(hit, Some(local.x));
            if hit != mapped
                && out.state.cursor.pointer_interaction(
                    ui,
                    response,
                    mapped,
                    clean,
                    ui.is_being_dragged(response.id),
                )
                && let Some(range) = out.state.cursor.char_range()
            {
                logical = range;
                out.cursor_range = Some(range);
                out.state.clone().store(ui.ctx(), response.id);
                ui.ctx().request_repaint();
            }
        }
        let visual = self.mirror(logical.primary, None);
        if logical == native && native.is_empty() && visual == native.primary {
            return;
        }
        let old = clean.pos_from_cursor(native.primary);
        let dx = clean.pos_from_cursor(visual).left() - old.left();
        let range = logical.as_sorted_char_range();
        let selected = range.start.0..range.end.0;
        let spans = self.spans(selected.clone());
        let replace = native != logical || (!selected.is_empty() && spans.as_slice() != [selected]);
        if dx == 0. && !replace {
            return;
        }

        // Retain egui's original blink timing, clipping and glyph colours.
        // Only the text shape owned by this response and its caret move.
        let mut painted = clean.clone();
        if replace {
            for span in spans {
                let range = CCursorRange::two(CCursor::new(span.start), CCursor::new(span.end));
                paint_text_selection(&mut painted, ui.visuals(), &range, None);
            }
        }
        let origin = out.galley_pos;
        let stroke = ui.visuals().text_cursor.stroke;
        ui.ctx().graphics_mut(|layers| {
            let list = layers.entry(response.layer_id);
            let Some(index) = list.all_entries().position(|entry| {
                matches!(&entry.shape, Shape::Text(t) if t.pos == origin && Arc::ptr_eq(&t.galley, &out.galley))
            }) else { return; };
            if replace {
                list.mutate_shape(ShapeIdx(index), |entry| {
                    if let Shape::Text(t) = &mut entry.shape {
                        t.galley = painted.clone();
                    }
                });
            }
            if dx != 0. {
                list.mutate_shape(ShapeIdx(index + 1), |entry| {
                    if let Shape::LineSegment { points, stroke: s } = &mut entry.shape
                        && *s == stroke
                        && (points[0].x - origin.x - old.left()).abs() < 1.
                    {
                        for p in points {
                            p.x += dx;
                        }
                    }
                });
            }
        });
        if dx != 0. && ui.memory(|m| m.owns_ime_events(response.id)) {
            let scale = ui
                .ctx()
                .layer_transform_to_global(response.layer_id)
                .unwrap_or_default()
                .scaling;
            ui.output_mut(|o| {
                if let Some(ime) = &mut o.ime {
                    ime.cursor_rect = ime.cursor_rect.translate(egui::vec2(dx * scale, 0.));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manuscript_fallback_preserves_logical_source_cells() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::system_fallbacks());
        let mut output = ctx.run_ui(Default::default(), |ui| {
            crate::files::reading::Reading::default().font(ui);
            for source in [
                "Aé 日 🌊 שלום مرحبا end",
                "Aé 日 🌊 שxום مرحبا end",
                "Aé 日 🌊 שלום مxحبا end",
                "Left שלום and مرحبا right",
                "שלום مرحبا",
            ] {
                let raw = plain(ui, &source, 580., true);
                let fixed = Prepared::from(raw.clone());
                let cells = |g: &Galley| {
                    g.rows
                        .iter()
                        .flat_map(|row| row.glyphs.iter().map(|g| g.chr))
                        .collect::<String>()
                };
                assert_eq!(cells(&fixed.galley), source);
                let advance = |g: &Galley| {
                    g.rows
                        .iter()
                        .flat_map(|r| &r.glyphs)
                        .map(|g| g.advance_width)
                        .sum::<f32>()
                };
                assert_eq!(advance(&fixed.galley), advance(&raw));
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn partial_selection_can_cross_multiple_direction_changes() {
        let geometry = Geometry {
            runs: vec![3..7, 8..12, 13..18],
            ..Default::default()
        };
        // The last two letters of the first word and first letter of
        // the last word sit on opposite sides of the intervening text.
        assert_eq!(geometry.spans(5..14), [3..5, 7..13, 17..18]);
        let inside = geometry.spans(4..5);
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0], 5..6);
        assert_eq!(geometry.spans(1..15), [1..13, 16..18]);
        assert!(geometry.spans(5..5).is_empty());
    }
}
