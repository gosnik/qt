//! Literal search of the current draft. A revision is unique across tabs,
//! reopenings and undo. Only the visible rows need formatted snippets.
use super::*;
use egui::{Key, Modifiers, TextEdit, Ui};

#[derive(Default)]
pub(super) struct Find {
    open: bool,
    pub(super) requested: bool,
    query: String,
    replacement: String,
    pending: Option<Receiver<Matches>>,
    ready: Option<Matches>,
    jump: Option<(Revision, bool)>,
    message: String,
    reveal: bool,
    after_replace: Option<Revision>,
    message_revision: Option<Revision>,
}

struct Matches {
    revision: Revision,
    query: String,
    chars: usize,
    hits: Vec<Hit>,
}

#[derive(Clone, Copy)]
struct Hit {
    byte: u32,
    character: u32,
    line: u32,
}

impl Matches {
    fn scan(revision: Revision, text: &str, query: String) -> Self {
        let mut hits = Vec::new();
        let (mut position, mut character, mut line) = (0, 0, 1);
        for (byte, _) in text.match_indices(&query) {
            let previous = &text[position..byte];
            character += previous.chars().count();
            line += previous.bytes().filter(|b| *b == b'\n').count();
            hits.push(Hit {
                byte: byte as u32,
                character: character as u32,
                line: line as u32,
            });
            position = byte;
        }
        Self {
            revision,
            chars: query.chars().count(),
            query,
            hits,
        }
    }

    fn span(&self, index: usize) -> [usize; 2] {
        let start = self.hits[index].character as usize;
        [start, start + self.chars]
    }

    fn locate(&self, selection: [usize; 2]) -> (usize, Option<usize>) {
        let [a, b] = selection;
        let at = self
            .hits
            .partition_point(|hit| (hit.character as usize) < a.min(b));
        let current = (at < self.hits.len() && self.span(at) == [a.min(b), a.max(b)]).then_some(at);
        (at, current)
    }

    fn snippet(&self, text: &str, index: usize) -> String {
        let hit = self.hits[index];
        let at = hit.byte as usize;
        let left = &text[text.ceil_char_boundary(at.saturating_sub(44))..at];
        let right = &text[at..text.floor_char_boundary((at + 140).min(text.len()))];
        let left = left.rsplit('\n').next().unwrap_or_default().trim_start();
        let right = right.split('\n').next().unwrap_or_default().trim_end();
        format!("{}    {left}{right}", hit.line)
    }
}

impl Find {
    pub(super) fn highlight(
        &mut self,
        ui: &Ui,
        output: &egui::text_edit::TextEditOutput,
        selection: Option<[usize; 2]>,
        page: Option<&qt_novel::page::Page>,
    ) {
        let reveal = std::mem::take(&mut self.reveal);
        if output.response.response.has_focus() {
            return;
        }
        let Some(found) = &self.ready else { return };
        let Some(i) = selection.and_then(|span| found.locate(span).1) else {
            return;
        };
        let [a, b] = found.span(i).map(|n| {
            let n = page.map_or(n, |p| p.display(n));
            output
                .galley
                .layout_from_cursor(egui::text::CCursor::new(n))
        });
        let offset = output.galley_pos.to_vec2() - egui::vec2(output.galley.rect.left(), 0.);
        if reveal {
            ui.scroll_to_rect(
                output.galley.pos_from_layout_cursor(&a).translate(offset),
                Some(egui::Align::Center),
            );
        }
        for index in a.row..=b.row {
            let Some(row) = output.galley.rows.get(index) else {
                break;
            };
            let mut rect = row.rect();
            if index == a.row {
                rect.min.x = row.pos.x + row.x_offset(a.column);
            }
            if index == b.row {
                rect.max.x = row.pos.x + row.x_offset(b.column);
            }
            ui.painter().rect_filled(
                rect.translate(offset),
                2.,
                ui.visuals().selection.bg_fill.gamma_multiply(0.55),
            );
        }
    }

    fn refresh(&mut self, ui: &Ui, engine: &qt_core::Engine, doc: &Document) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(found) => {
                    self.ready = Some(found);
                    self.pending = None;
                }
                Err(async_channel::TryRecvError::Closed) => self.pending = None,
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
        if self
            .ready
            .as_ref()
            .is_some_and(|r| r.revision != doc.revision() || r.query != self.query)
        {
            self.ready = None;
        }
        if self.query.is_empty() || self.ready.is_some() || self.pending.is_some() {
            return;
        }
        let query = self.query.clone();
        let revision = doc.revision();
        let snapshot = doc.text().to_owned();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let ctx = ui.ctx().clone();
        engine.runtime_handle().spawn_blocking(move || {
            let found = Matches::scan(revision, &snapshot, query);
            if tx.try_send(found).is_ok() {
                ctx.request_repaint();
            }
        });
    }
}

enum Action {
    Jump(usize),
    Replace(usize),
    All,
}

impl Files {
    pub(super) fn find_replace(&mut self, ui: &mut Ui) {
        let Some(doc) = self
            .selected
            .as_ref()
            .and_then(|path| self.documents.get_mut(path))
        else {
            return;
        };
        let editor = egui::Id::new(("document", doc.id(), doc.session()));
        let query_id = editor.with("find");
        let replace_id = editor.with("replacement");
        let focused = ui.memory(|m| m.focused());
        let owns = focused.is_some_and(|id| [editor, query_id, replace_id].contains(&id));
        let search = &mut self.find;
        if search.after_replace.take() == Some(doc.revision()) {
            // A click outside TextEdit surrenders focus at the end of the
            // button frame. Restore it on the following input pass.
            self.keyboard_target = Some(crate::layouts::Pane::Editor);
        }
        if search.message_revision != Some(doc.revision()) {
            search.message.clear();
        }
        let shortcut = std::mem::take(&mut search.requested)
            || owns
                && ui.input_mut(|i| {
                    // egui's logical match for Find ignores an extra Alt. Leave
                    // that chord for the manuscript's Footnote action.
                    !i.events.iter().any(|event| {
                        matches!(event, egui::Event::Key {
                    key: Key::F, pressed: true, modifiers, ..
                } if modifiers.alt)
                    }) && i.consume_key(Modifiers::COMMAND, Key::F)
                });
        // egui may have cleared focus before handing Escape to the widgets.
        let close = search.open
            && (owns
                || (focused.is_none()
                    && ui.memory(|m| {
                        [editor, query_id, replace_id]
                            .into_iter()
                            .any(|id| m.had_focus_last_frame(id))
                    })))
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let toggle = (search.open || !is_markdown(doc.path()))
            && ui
                .small_button(if search.open {
                    "Hide find"
                } else {
                    "Find and replace"
                })
                .on_hover_text("Ctrl/Cmd+F in the editor")
                .clicked();
        if close || (search.open && toggle) {
            *search = Find {
                query: std::mem::take(&mut search.query),
                replacement: std::mem::take(&mut search.replacement),
                ..Default::default()
            };
            self.request_focus(true);
            return;
        }
        if shortcut || toggle {
            search.open = true;
        }
        if !search.open {
            return;
        }
        let selection = self
            .recovery
            .cursors
            .get(doc.path())
            .copied()
            .unwrap_or([0, 0]);
        if shortcut {
            ui.memory_mut(|m| m.request_focus(query_id));
            let mut state = TextEdit::load_state(ui.ctx(), query_id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(search.query.chars().count()),
                )));
            state.store(ui.ctx(), query_id);
        }
        let enter = focused == Some(query_id);
        let step = if owns {
            ui.input_mut(|i| {
                if (enter && i.consume_key(Modifiers::SHIFT, Key::Enter))
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp)
                {
                    Some(true)
                } else if (enter && i.consume_key(Modifiers::NONE, Key::Enter))
                    || i.consume_key(Modifiers::ALT, Key::ArrowDown)
                {
                    Some(false)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let q = ui.add(
                TextEdit::singleline(&mut search.query)
                    .id(query_id)
                    .desired_width(175.)
                    .hint_text("Find in this draft"),
            );
            if toggle {
                q.request_focus();
            }
            if q.changed() {
                search.jump = None;
                search.message.clear();
            }
            if doc.text().len() >= u32::MAX as usize {
                search.ready = None;
                ui.label("Draft too large to search");
                return;
            }
            search.refresh(ui, &self.engine, doc);
            if !search.query.is_empty()
                && let Some(back) = step
            {
                search.jump = Some((doc.revision(), back));
            }
            let Some(found) = &search.ready else {
                if !search.query.is_empty() {
                    ui.weak("Searching…");
                }
                return;
            };
            let n = found.hits.len();
            if n == 0 {
                ui.weak("No matches");
                search.jump = None;
                return;
            }
            let (at, current) = found.locate(selection);
            let previous = ui
                .button("Previous")
                .on_hover_text("Shift+Enter or Alt+Up")
                .clicked();
            let next = ui
                .button("Next")
                .on_hover_text("Enter or Alt+Down")
                .clicked();
            let queued = search
                .jump
                .take()
                .filter(|(r, _)| *r == doc.revision() && owns);
            if previous || next || queued.is_some() {
                let back = previous || queued.is_some_and(|(_, back)| back);
                action = Some(Action::Jump(if back {
                    (at + n - 1) % n
                } else {
                    (at + usize::from(current.is_some())) % n
                }));
            }
            if let Some(i) = current {
                ui.label(format!("{} of {n}", i + 1));
            } else {
                ui.label(format!("{n} matches"));
            }
        });
        let Some(found) = &search.ready else { return };
        let n = found.hits.len();
        if n == 0 {
            return;
        }
        let (_, current) = found.locate(selection);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut search.replacement)
                    .id(replace_id)
                    .desired_width(175.)
                    .hint_text("Replace with"),
            );
            if ui
                .add_enabled(current.is_some(), egui::Button::new("Replace"))
                .on_disabled_hover_text("Select a match first")
                .clicked()
            {
                action = current.map(Action::Replace);
            }
            if ui.button("Replace all").clicked() {
                action = Some(Action::All);
            }
            if !search.message.is_empty() {
                ui.weak(&search.message);
            }
        });
        let height = crate::views::scene_row_height(ui);
        let stride = height + ui.spacing().item_spacing.y;
        let mut area = egui::ScrollArea::vertical()
            .id_salt((query_id, &found.query))
            .max_height(stride * 3.0 - ui.spacing().item_spacing.y);
        if let Some(Action::Jump(index)) = action {
            area = area.vertical_scroll_offset(index.saturating_sub(1) as f32 * stride);
        }
        area.show_rows(ui, height, n, |ui, rows| {
            for i in rows {
                let label = found.snippet(doc.text(), i);
                if ui
                    .add_sized(
                        [ui.available_width(), height],
                        egui::Button::selectable(current == Some(i), "")
                            .left_text(label)
                            .truncate(),
                    )
                    .clicked()
                {
                    action = Some(Action::Jump(i));
                }
            }
        });
        let Some(action) = action else {
            return;
        };
        match action {
            Action::Jump(i) => {
                // Reveal the range without transferring keyboard input to
                // TextEdit. Repeated Enter must never replace a search hit.
                self.recovery
                    .cursors
                    .insert(doc.path().to_owned(), found.span(i));
                self.recovery.restore.insert(doc.path().to_owned());
                search.reveal = true;
                ui.memory_mut(|m| m.request_focus(query_id));
                ui.ctx().request_repaint();
            }
            Action::Replace(_) | Action::All => {
                let count = if matches!(action, Action::All) { n } else { 1 };
                let growth = search
                    .replacement
                    .len()
                    .saturating_sub(found.query.len())
                    .saturating_mul(count);
                if growth > 0
                    && doc.text().len().saturating_add(growth)
                        > qt_core::editor_files::DEFAULT_MAX_FILE_BYTES as usize
                {
                    search.message_revision = Some(doc.revision());
                    search.message = "Replacement exceeds the 2 MiB file limit.".into();
                    return;
                }
                let index = if let Action::Replace(i) = action {
                    i
                } else {
                    0
                };
                let hit = found.hits[index];
                // A search can be opened before TextEdit ever receives input.
                // Give even that first replacement its own undo boundary.
                let mut state = TextEdit::load_state(ui.ctx(), editor).unwrap_or_default();
                let mut undo = state.undoer();
                let [a, b] = found.span(index);
                undo.add_undo(&(
                    egui::text::CCursorRange::two(
                        egui::text::CCursor::new(a),
                        egui::text::CCursor::new(b),
                    ),
                    doc.text().to_owned(),
                ));
                state.set_undoer(undo);
                state.store(ui.ctx(), editor);
                if count == 1 {
                    let at = hit.byte as usize;
                    if doc
                        .edit(found.revision, |s| {
                            s.replace_range(at..at + found.query.len(), &search.replacement)
                        })
                        .is_err()
                    {
                        return;
                    }
                } else {
                    replace_all(doc, &found.query, &search.replacement);
                }
                self.last_document_edit = Some(Instant::now());
                search.message = format!("Replaced {count}");
                let start = hit.character as usize;
                let span = [start, start + search.replacement.chars().count()];
                self.recovery.cursors.insert(doc.path().to_owned(), span);
                self.recovery.restore.insert(doc.path().to_owned());
                search.ready = None;
                search.after_replace = Some(doc.revision());
                search.message_revision = Some(doc.revision());
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_enter_navigates_unicode_drafts_and_stale_results_do_not_jump() {
        let dir = tempfile::tempdir().unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            dir.path(),
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let mut files = Files::new(engine, false);
        let text = "café 🌙 pier\n港 pier";
        files.show_document("test.md".into(), text.into());
        let doc = files.active().unwrap();
        let id = egui::Id::new(("document", doc.id(), doc.session())).with("find");
        let revision = doc.revision();
        files.find.open = true;
        files.find.query = "pier".into();
        files.find.ready = Some(Matches::scan(revision, text, "pier".into()));
        let ctx = egui::Context::default();
        let frame = |files: &mut Files, key: Option<(Key, Modifiers)>| {
            let mut input = egui::RawInput::default();
            if let Some((key, modifiers)) = key {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                });
            }
            ctx.run_ui(input, |ui| {
                if key.is_none() {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                files.editor(ui, true);
            })
            .drop_without_applying_deltas();
        };
        frame(&mut files, None);
        for (mods, expected) in [
            (Modifiers::NONE, [7, 11]),
            (Modifiers::NONE, [14, 18]),
            (Modifiers::NONE, [7, 11]),
            (Modifiers::SHIFT, [14, 18]),
        ] {
            frame(&mut files, Some((Key::Enter, mods)));
            assert_eq!(files.atlas_selection(), Some(expected));
            assert!(ctx.memory(|m| m.has_focus(id)));
            assert_eq!(files.active().unwrap().text(), text);
        }
        let (tx, rx) = async_channel::bounded(1);
        tx.try_send(files.find.ready.take().unwrap()).ok().unwrap();
        files.find.pending = Some(rx);
        files.show_document("new.md".into(), "short".into());
        frame(&mut files, None);
        assert!(
            files
                .find
                .ready
                .as_ref()
                .is_none_or(|r| r.revision != revision)
        );
        assert_eq!(files.active().unwrap().text(), "short");
    }
}
