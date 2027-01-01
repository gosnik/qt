//! A passage is a bounded view into the live project document. The editor's
//! undo and IME operate in passage coordinates, disk saves use the whole file.
use super::*;
use egui::TextBuffer;
use egui::text::CharIndex;
use std::ops::Range;

#[derive(Default)]
pub(super) enum Focus {
    #[default]
    Enter,
    Full,
    Passage(Passage),
}

pub(super) struct Passage {
    id: egui::Id,
    revision: Revision,
    bytes: Range<usize>,
    start: usize,
    window: Option<Box<page::Window>>,
    last_cursor: Option<[usize; 2]>,
}

fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}
impl Passage {
    // Opening the bounded editor creates its own caret. Keep the document's
    // selection until the author moves that caret or changes the passage.
    fn moved(&mut self, range: [usize; 2]) -> bool {
        self.last_cursor
            .replace(range)
            .is_some_and(|old| old != range)
    }

    fn new(doc: &Document, [a, b]: [usize; 2]) -> Option<Self> {
        let start = a.min(b);
        let bytes = byte(doc.text(), start)..byte(doc.text(), a.max(b));
        (!bytes.is_empty()).then(|| Self {
            id: egui::Id::new(("passage", doc.id(), doc.revision(), start, a.max(b))),
            revision: doc.revision(),
            bytes,
            start,
            window: None,
            last_cursor: None,
        })
    }
}

struct Slice<'a> {
    doc: &'a mut Document,
    passage: &'a mut Passage,
}
impl TextBuffer for Slice<'_> {
    fn as_str(&self) -> &str {
        if self.doc.revision() != self.passage.revision {
            return "";
        }
        self.doc
            .text()
            .get(self.passage.bytes.clone())
            .unwrap_or_default()
    }
    fn is_mutable(&self) -> bool {
        self.doc.revision() == self.passage.revision
    }
    fn insert_text(&mut self, text: &str, index: CharIndex) -> usize {
        let at = self.passage.bytes.start + byte(self.as_str(), index.0);
        if self
            .doc
            .edit(self.passage.revision, |s| s.insert_str(at, text))
            .is_err()
        {
            return 0;
        }
        self.passage.bytes.end += text.len();
        self.passage.revision = self.doc.revision();
        text.chars().count()
    }
    fn delete_char_range(&mut self, range: Range<CharIndex>) {
        let text = self.as_str();
        let start = self.passage.bytes.start + byte(text, range.start.0);
        let end = self.passage.bytes.start + byte(text, range.end.0);
        if start < end
            && self
                .doc
                .edit(self.passage.revision, |s| s.replace_range(start..end, ""))
                .is_ok()
        {
            self.passage.bytes.end -= end - start;
            self.passage.revision = self.doc.revision();
        }
    }
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Slice<'static>>()
    }
}

impl Files {
    pub fn selected_excerpt(&self) -> Option<&str> {
        self.excerpt_at(self.atlas_selection()?)
    }

    pub(super) fn excerpt_at(&self, range: [usize; 2]) -> Option<&str> {
        let doc = self.active()?;
        if range[0] == range[1] {
            return None;
        }
        let passage = Passage::new(doc, range)?;
        doc.text().get(passage.bytes)
    }

    pub fn show_full_document(&mut self) {
        if let Some([caret, _]) = self.atlas_selection() {
            self.restore_atlas_selection([caret, caret]);
        }
        self.focus_mode = Focus::Full;
    }

    pub fn leave_focus(&mut self) {
        self.focus_mode = Focus::Enter;
    }

    pub fn focus(&mut self, ui: &mut egui::Ui, writing: bool) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let selection = self.atlas_selection();
        let Some(doc) = self.documents.get_mut(&path) else {
            return;
        };
        let projected = writing && is_markdown(&path) && !self.page.source;
        if matches!(self.focus_mode, Focus::Enter) {
            self.focus_mode = selection.and_then(|range| Passage::new(doc, range)).map_or(
                Focus::Full,
                |mut passage| {
                    if projected {
                        let end = passage.start + doc.text()[passage.bytes.clone()].chars().count();
                        let Some(window) = self.page.window(doc, [passage.start, end]) else {
                            return Focus::Full;
                        };
                        passage.window = Some(Box::new(window));
                        passage.id = passage.id.with("prose");
                    }
                    Focus::Passage(passage)
                },
            );
            self.keyboard_target = Some(crate::layouts::Pane::Editor);
        }
        if let Focus::Passage(p) = &self.focus_mode
            && (p.revision != doc.revision() || p.window.is_some() != projected)
        {
            self.focus_mode = Focus::Full;
            self.notice = "Document or view changed · returned to the full text".into();
        }
        let label = ui
            .horizontal_wrapped(|ui| {
                let label = ui.strong(path.display().to_string()).id;
                match &self.focus_mode {
                    Focus::Passage(p) => {
                        let words = match &p.window {
                            Some(window) => window.word_count(&self.page.projection(doc)),
                            None => qt_novel::words(&doc.text()[p.bytes.clone()]),
                        };
                        ui.weak(format!(
                            "Selected passage  ·  {words} {}",
                            if words == 1 { "word" } else { "words" }
                        ));
                        if ui.button("Show full document").clicked() {
                            self.focus_mode = Focus::Full;
                            self.keyboard_target = Some(crate::layouts::Pane::Editor);
                        }
                    }
                    _ => {
                        if ui
                            .add_enabled(
                                selection.is_some_and(|[a, b]| a != b),
                                egui::Button::new("Focus selection"),
                            )
                            .on_disabled_hover_text("Select a passage or function first")
                            .clicked()
                        {
                            self.focus_mode = Focus::Enter;
                            ui.ctx().request_repaint();
                        }
                    }
                }
                label
            })
            .inner;
        ui.separator();
        if let Focus::Passage(passage) = &mut self.focus_mode {
            self.reading
                .zoom_at(ui, ui.available_rect_before_wrap(), writing);
            let id = passage.id;
            if self.keyboard_target.take().is_some() {
                ui.memory_mut(|m| m.request_focus(id));
            }
            if let Some(window) = &mut passage.window {
                let column = self.reading.column(ui.available_rect_before_wrap());
                let ([start, end], cursor) = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                        let fill = ui.visuals().faint_bg_color;
                        egui::Frame::new()
                            .fill(fill)
                            .inner_margin(egui::Margin::symmetric(20, 14))
                            .show(ui, |ui| {
                                ui.set_min_height(ui.available_height());
                                egui::ScrollArea::vertical()
                                    .id_salt(id)
                                    .show(ui, |ui| {
                                        let size = self.reading.font(ui);
                                        window.edit(ui, &mut self.page, doc, id, label, size)
                                    })
                                    .inner
                            })
                            .inner
                    })
                    .inner;
                let edited = passage.revision != doc.revision();
                if edited {
                    passage.start = start;
                    passage.bytes = byte(doc.text(), start)..byte(doc.text(), end);
                    passage.revision = doc.revision();
                    self.last_document_edit = Some(Instant::now());
                    ui.ctx()
                        .data_mut(|d| d.insert_temp("quiet-writing".into(), true));
                    if self.reading.autosave_enabled() {
                        self.autosave.note_edit(&path, doc.revision());
                    }
                }
                if let Some(range) = cursor
                    && (passage.moved(range) || edited)
                {
                    self.recovery.cursors.insert(path.clone(), range);
                }
                self.recovery.restore.insert(path);
                return;
            }
            let mut slice = Slice { doc, passage };
            egui::ScrollArea::vertical().id_salt(id).show(ui, |ui| {
                if writing {
                    self.reading.font(ui);
                }
                let output = document_field(
                    ui,
                    id,
                    &mut slice,
                    |ui, text, width| logical::plain(ui, text, width, writing),
                    |field| {
                        let field = field.desired_width(f32::INFINITY).desired_rows(15);
                        if writing {
                            field
                        } else {
                            field.code_editor().lock_focus(true)
                        }
                    },
                )
                .response
                .response
                .labelled_by(label);
                if output.changed() && writing && is_markdown(&path) {
                    self.last_document_edit = Some(Instant::now());
                    ui.ctx()
                        .data_mut(|d| d.insert_temp("quiet-writing".into(), true));
                    if self.reading.autosave_enabled() {
                        self.autosave.note_edit(&path, slice.doc.revision());
                    }
                }
                // Passage coordinates are local to the slice. Only publish
                // them while this focused editor owns the cursor; otherwise a
                // background frame must not overwrite the document bookmark.
                if output.has_focus()
                    && let Some(range) =
                        egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range())
                {
                    let start = slice.passage.start;
                    let span = [
                        start + range.secondary.index.0,
                        start + range.primary.index.0,
                    ];
                    if slice.passage.moved(span) || output.changed() {
                        self.recovery.cursors.insert(path.clone(), span);
                    }
                }
            });
            self.recovery.restore.insert(path);
        } else if writing {
            self.reading_surface(ui, label);
        } else {
            self.edit_surface(ui, false, label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passage_edits_preserve_unicode_neighbors_and_reject_stale_ranges() {
        let mut docs = Documents::new(Path::new("project"));
        let doc = docs.open(EditorFile {
            path: "part.md".into(),
            contents: "前🌿café後".into(),
        });
        let mut passage = Passage::new(doc, [6, 1]).unwrap();
        let mut slice = Slice {
            doc,
            passage: &mut passage,
        };
        assert_eq!(slice.as_str(), "🌿café");
        slice.delete_char_range(CharIndex(0)..CharIndex(999));
        assert_eq!(slice.insert_text("手稿", CharIndex(0)), 2);
        assert_eq!(slice.doc.text(), "前手稿後");
        slice.doc.edit(slice.doc.revision(), |s| s.clear()).unwrap();
        assert_eq!(slice.insert_text("stale", CharIndex(1)), 0);
        assert_eq!(slice.doc.text(), "");
    }
}
