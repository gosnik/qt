//! A reference borrows an open buffer only during painting. A restored pin
//! never authorizes a disk read or changes the primary document.
use crate::files::Files;
use egui::{
    TextEdit, Ui,
    text::{CCursor, CCursorRange},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    path: Option<PathBuf>,
    zoom_steps: i8,
    scroll: f32,
    #[serde(default)]
    page: usize,
    selection: Option<[usize; 2]>,
    #[serde(skip)]
    focused: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence: Vec<Evidence>,
    #[serde(skip)]
    feedback: String,
}

/// A link to an exact editor revision. Never persist an excerpt or authorize
/// opening a file based on an ID read from the layout.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Evidence {
    path: PathBuf,
    span: [usize; 2],
    revision: String,
}

impl Evidence {
    fn matches(&self, text: &str) -> bool {
        self.span[0] != self.span[1]
            && self.span[0].max(self.span[1]) <= text.chars().count()
            && self.revision == qt_novel::writer_profile::digest(text)
    }
}

impl Reference {
    pub fn research(&mut self, ui: &mut Ui, files: &mut Files) {
        const LIMIT: usize = 32;
        let selection = files
            .selected_path()
            .zip(files.atlas_selection())
            .filter(|(path, [a, b])| path.is_relative() && a != b);
        let mut jump = None;
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    selection.is_some() && self.evidence.len() < LIMIT,
                    egui::Button::new("Pin selection"),
                )
                .on_hover_text("Link the selected editor passage to this exact buffer revision")
                .on_disabled_hover_text(if self.evidence.len() >= LIMIT {
                    "Remove a link to add another"
                } else {
                    "Select text in the editor first"
                })
                .clicked()
                && let Some((path, span)) = selection
                && let Some(doc) = files.open_documents().get(&path)
            {
                let link = Evidence {
                    revision: qt_novel::writer_profile::digest(doc.text()),
                    path,
                    span,
                };
                self.feedback.clear();
                if !self.evidence.contains(&link) {
                    self.evidence.insert(0, link);
                }
            }
            ui.menu_button(format!("Evidence ({})", self.evidence.len()), |ui| {
                if self.evidence.is_empty() {
                    ui.weak("Pin a selection from the editor.");
                }
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        for (i, link) in self.evidence.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.small_button("Remove").clicked() {
                                    remove = Some(i);
                                    ui.close();
                                }
                                let [a, b] = link.span;
                                let label =
                                    format!("{} · {}–{}", link.path.display(), a.min(b), a.max(b));
                                if ui
                                    .add(egui::Button::new(&label).truncate())
                                    .on_hover_text(&label)
                                    .clicked()
                                {
                                    jump = Some(i);
                                    ui.close();
                                }
                            });
                        }
                    });
            });
        });
        if let Some(i) = jump {
            let link = &self.evidence[i];
            self.feedback = match files.open_documents().get(&link.path) {
                None => "Reopen the source in Explorer first.".into(),
                Some(doc) if !link.matches(doc.text()) => {
                    "Source changed. Select the revised passage and pin it again.".into()
                }
                Some(_) => {
                    if files.reveal_open_range(&link.path, link.span) {
                        ui.ctx().request_repaint();
                        String::new()
                    } else {
                        "Wait for the project to finish opening.".into()
                    }
                }
            };
        }
        if let Some(i) = remove {
            self.evidence.remove(i);
            self.feedback.clear();
        }
        if !self.feedback.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.feedback);
        }
        self.ui(ui, 0, files);
    }

    pub fn ui(&mut self, ui: &mut Ui, index: u32, files: &Files) {
        self.show(ui, index, files, None);
    }

    pub fn draft(&mut self, ui: &mut Ui, files: &Files, changed: bool) {
        let path = files.selected_path();
        if path != self.path {
            *self = Self {
                path,
                zoom_steps: self.zoom_steps,
                ..Default::default()
            };
        } else if changed {
            self.selection = None;
            self.focused = false;
        }
        self.show(ui, 0, files, Some(changed));
    }

    fn show(&mut self, ui: &mut Ui, index: u32, files: &Files, draft: Option<bool>) {
        if self.path.is_none() {
            self.path = files.selected_path();
        }
        let docs = files.open_documents();
        ui.horizontal_wrapped(|ui| {
            let title = self
                .path
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Choose a file");
            if draft.is_some() {
                ui.strong(title);
            } else {
                egui::ComboBox::from_id_salt(("reference", index))
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for doc in docs.iter() {
                            if ui
                                .selectable_label(
                                    self.path.as_deref() == Some(doc.path()),
                                    doc.path().display().to_string(),
                                )
                                .clicked()
                            {
                                *self = Self {
                                    path: Some(doc.path().to_owned()),
                                    zoom_steps: self.zoom_steps,
                                    evidence: std::mem::take(&mut self.evidence),
                                    ..Default::default()
                                };
                            }
                        }
                    });
            }
            self.zoom_steps = self.zoom_steps.clamp(-3, 8);
            if ui
                .add_enabled(self.zoom_steps > -3, egui::Button::new("−"))
                .on_hover_text("Zoom out")
                .clicked()
            {
                self.zoom_steps -= 1;
            }
            if ui
                .button(format!("{}%", 100 + i32::from(self.zoom_steps) * 10))
                .on_hover_text("Reset zoom")
                .clicked()
            {
                self.zoom_steps = 0;
            }
            if ui
                .add_enabled(self.zoom_steps < 8, egui::Button::new("+"))
                .on_hover_text("Zoom in")
                .clicked()
            {
                self.zoom_steps += 1;
            }
            #[cfg(feature = "vello-preview")]
            if draft.is_some() {
                crate::preview_gpu::picker(ui);
            }
        });
        let Some(path) = &self.path else {
            ui.weak("Open a file in the editor to pin it here.");
            return;
        };
        let Some(doc) = docs.get(path) else {
            ui.weak(format!(
                "Reopen {} in Explorer or choose another open file.",
                path.display()
            ));
            return;
        };
        // Bound galley layout and selection work independently of file size.
        const PAGE: usize = 128 * 1024;
        let source = doc.text();
        let pages = source.len().div_ceil(PAGE).max(1);
        let previous = self.page;
        self.page = self.page.min(pages - 1);
        if pages > 1 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.weak(format!("{} / {pages}", self.page + 1));
                if ui
                    .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                    .clicked()
                {
                    self.page += 1;
                }
            });
        }
        if self.page != previous {
            self.scroll = 0.;
            self.selection = None;
            self.focused = false;
        }
        let start = source.floor_char_boundary(self.page * PAGE);
        let end = source.floor_char_boundary((self.page + 1) * PAGE);
        let id = egui::Id::new(("reference", index, doc.id(), doc.session(), self.page));
        let id = if let Some(changed) = draft {
            let id = id.with("draft-preview");
            if changed {
                TextEdit::store_state(ui.ctx(), id, Default::default());
            }
            id
        } else {
            id
        };
        let mut restore = false;
        ui.horizontal_wrapped(|ui| {
            ui.weak(if doc.dirty() {
                "Read only · Unsaved changes"
            } else {
                "Read only"
            })
            .on_hover_text(path.display().to_string());
            if self.selection.is_some_and(|[a, b]| a != b)
                && ui.small_button("Resume selection").clicked()
            {
                restore = true;
            }
        });
        let mut text = &source[start..end];
        if !self.focused
            && ui.memory(|m| m.owns_ime_events(id))
            && let Some([anchor, head]) = self.selection
        {
            let len = text.chars().count();
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(anchor.min(len)),
                CCursor::new(head.min(len)),
            )));
            state.store(ui.ctx(), id);
        }
        let mut font = egui::TextStyle::Body.resolve(ui.style());
        font.size *= 1. + f32::from(self.zoom_steps) * 0.1;
        // Use the same logical viewport at integer scales even when a
        // splitter lands on a half-point boundary at high DPI.
        let bounds = ui.available_size().floor();
        #[cfg(feature = "editor-load-probe")]
        let size = font.size;
        let mut scroll = egui::ScrollArea::vertical();
        if draft.is_some() {
            scroll = scroll.max_width(bounds.x).max_height(bounds.y);
        }
        #[cfg(feature = "editor-load-probe")]
        let layout_start = std::time::Instant::now();
        let mut output = scroll
            .id_salt(id)
            .vertical_scroll_offset(self.scroll.max(0.))
            .show(ui, |ui| {
                TextEdit::multiline(&mut text)
                    .id(id)
                    .font(font)
                    .frame(egui::Frame::NONE)
                    .desired_width(ui.available_width())
                    .show(ui)
            });
        #[cfg(feature = "editor-load-probe")]
        let layout_us = layout_start.elapsed().as_micros();
        #[cfg(feature = "vello-preview")]
        if draft.is_some() {
            crate::preview_gpu::request(ui, &output.inner, output.inner_rect);
        }
        #[cfg(feature = "editor-load-probe")]
        if draft.is_some() && std::env::var_os("QT_PREVIEW_TIMINGS").is_some() {
            let rect = output.inner_rect;
            let lengths = output
                .inner
                .galley
                .rows
                .iter()
                .map(|row| row.char_count_including_newline().0.to_string())
                .collect::<Vec<_>>()
                .join(",");
            eprintln!(
                "qt-preview egui scale={} size={} x={} y={} width={} height={} rows={} scroll={} dirty={} layout_us={layout_us} cells={lengths}",
                ui.ctx().pixels_per_point(),
                size,
                rect.left(),
                rect.top(),
                rect.width(),
                rect.height(),
                output.inner.galley.rows.len(),
                output.state.offset.y,
                doc.dirty()
            );
        }
        // TextEdit feeds even immutable buffers to its shared undo stack.
        // A passive panel must not retain copies of past drafts.
        output.inner.state.clear_undoer();
        self.scroll = output.state.offset.y;
        if restore {
            output.inner.response.request_focus();
            self.focused = false;
            ui.ctx().request_repaint();
            return;
        }
        self.focused = output.inner.response.has_focus();
        if self.focused
            && let Some(range) = output.inner.cursor_range
        {
            self.selection = Some([range.secondary.index.0, range.primary.index.0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_retains_backward_unicode_ranges_without_copying_prose() {
        let text = "🌊 harbour";
        let mut view = Reference::default();
        view.evidence.push(Evidence {
            path: "scene.md".into(),
            span: [9, 2],
            revision: qt_novel::writer_profile::digest(text),
        });
        let encoded = serde_json::to_string(&view).unwrap();
        assert!(!encoded.contains("harbour"));
        let mut restored: Reference = serde_json::from_str(&encoded).unwrap();
        let link = &mut restored.evidence[0];
        assert_eq!(link.span, [9, 2]);
        assert!(link.matches(text));
        assert!(!link.matches("🌊 another"));
        link.span[0] = text.len();
        assert!(!link.matches(text));
    }
}
