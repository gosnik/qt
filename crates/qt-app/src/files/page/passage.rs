//! Keep the full parser context when a selection starts or ends inside markup.
//! Only the visible middle is editable. History checkpoints retain the source.
use super::*;

pub(in crate::files) struct Window {
    start: usize,
    prefix: usize,
    suffix: usize,
    selection: [usize; 2],
    history: History,
    refocus: bool,
    suggestion: Option<recovery::Suggestion>,
    message: Option<&'static str>,
}

impl Presentation {
    pub(in crate::files) fn window(&mut self, doc: &Document, raw: [usize; 2]) -> Option<Window> {
        let page = self.projection(doc);
        let [start, end] = raw.map(|p| page.display(p));
        if start >= end {
            return None;
        }
        let offset = |n| {
            page.text
                .char_indices()
                .nth(n)
                .map_or(page.text.len(), |(i, _)| i)
        };
        Some(Window {
            start,
            prefix: offset(start),
            suffix: page.text.len() - offset(end),
            selection: [0; 2],
            history: History::default(),
            refocus: false,
            suggestion: None,
            message: None,
        })
    }
}

impl Window {
    pub(in crate::files) fn excerpt<'a>(&self, page: &'a Page) -> &'a str {
        &page.text[self.prefix..page.text.len() - self.suffix]
    }

    pub(in crate::files) fn word_count(&self, page: &Page) -> usize {
        page.word_count_in(self.prefix..page.text.len() - self.suffix)
            .unwrap_or_default()
    }

    fn absolute(&self) -> [usize; 2] {
        self.selection.map(|n| self.start + n)
    }

    // Formatting prefixes changes complete lines. Matching the surrounding
    // text alone cannot protect an excerpt that ends halfway through a line.
    fn contains_selected_lines(&self, page: &Page) -> bool {
        let [a, b] = self.selection;
        let chars = self.excerpt(page).chars();
        let lo = a.min(b);
        let len = a.max(b) - lo;
        let starts_inside = self.prefix == 0
            || page.text[..self.prefix].ends_with('\n')
            || chars.clone().take(lo).any(|c| c == '\n');
        if !starts_inside {
            return false;
        }
        let ends_inside =
            self.suffix == 0 || page.text[page.text.len() - self.suffix..].starts_with('\n');
        ends_inside || chars.skip(lo + len.saturating_sub(1)).any(|c| c == '\n')
    }

    pub(in crate::files) fn edit(
        &mut self,
        ui: &mut egui::Ui,
        presentation: &mut Presentation,
        doc: &mut Document,
        id: Id,
        label: Id,
        size: f32,
    ) -> ([usize; 2], Option<[usize; 2]>) {
        let restore = std::mem::take(&mut self.refocus);
        if restore {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let revision = doc.revision();
        let time = ui.input(|i| i.time);
        let before = (cursor(self.selection), doc.text().to_owned());
        let mut page = presentation.projection(doc);
        if let Some(redo) = history_key(ui, id) {
            if let Some(range) = step_history(&mut self.history, doc, before.0, redo) {
                self.selection = indices(range);
                page = presentation.projection(doc);
                self.message = None;
            }
        } else {
            self.history.feed_state(time, &before);
        }
        if self
            .suggestion
            .as_ref()
            .is_some_and(|s| !s.matches(id, doc.revision(), self.absolute()))
        {
            self.suggestion = None;
        }
        let mut expanded = false;
        ui.horizontal_wrapped(|ui| {
            let [a, b] = self.absolute();
            let focused = ui.memory(|m| m.has_focus(id));
            let task = page.task_at([a, b]).filter(|&(marker, _)| {
                marker >= self.start && marker < self.start + self.excerpt(&page).chars().count()
            });
            let toggle = task.is_some_and(|(_, done)| task_button(ui, done, focused));
            let enter = task.is_some() && a == b && plain_return(ui, id)
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            for (name, key, kind) in [
                ("Bold", Key::B, Format::Bold),
                ("Italic", Key::I, Format::Italic),
            ] {
                let clicked = ui
                    .button(RichText::new(name).font(egui::FontId::proportional(14.)))
                    .clicked();
                if clicked
                    || (ui.memory(|m| m.has_focus(id))
                        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)))
                {
                    if clicked {
                        // Pointer focus settles after TextEdit. Restore the same
                        // selection on the next pass for keyboard commands.
                        self.refocus = true;
                        ui.ctx().request_repaint();
                    }
                    self.suggestion = None;
                    // Do not move an emphasis boundary belonging to prose outside Focus.
                    let end = self.start + self.excerpt(&page).chars().count();
                    let [a, b] = self.absolute();
                    let crosses = page.marks.iter().any(|m| {
                        m.format == kind
                            && m.visible.start < a.max(b)
                            && a.min(b) < m.visible.end
                            && (m.visible.start < self.start || m.visible.end > end)
                    });
                    if crosses {
                        self.message = Some("This style extends beyond the passage. Use Show full document to change it.");
                    } else if let Some(next) = page.format(doc.text(), [a, b], kind) {
                        self.history.add_undo(&before);
                        let _ = doc.edit(doc.revision(), |s| *s = next);
                        page = presentation.projection(doc);
                        self.message = None;
                    } else {
                        self.message = None;
                        self.suggestion = Some(recovery::Suggestion::new(&page,id,doc,kind,[a,b],self.start..=end));
                    }
                }
            }
            // Always consume the chord, even when the selected passage clips
            // a line. Otherwise TextEdit handles Ctrl+U as a deletion.
            let checklist = checklist_button(ui, task.is_some(), focused);
            if (toggle || enter || checklist) && revision == doc.revision() {
                self.message = Some("Show the full document to change this task.");
                let change = if toggle {
                    page.toggle_task(doc.text(), [a, b])
                } else if enter {
                    page.block_return(doc.text(), a)
                } else {
                    self.refocus = true;
                    ui.ctx().request_repaint();
                    if self.contains_selected_lines(&page) {
                        page.toggle_block(doc.text(), [a, b], BlockStyle::Checklist)
                    } else {
                        self.message = Some("Include the whole line in Focus to change the checklist.");
                        None
                    }
                };
                if let Some((next, adjusted)) = change {
                    // A projection outside the excerpt must not move when
                    // adding or exiting a task within a partial Focus view.
                    let prefix = &page.text[..self.prefix];
                    let suffix = &page.text[page.text.len() - self.suffix..];
                    if let Ok(parsed) = Page::parse(&next)
                        && let Some(middle) = parsed
                            .text
                            .strip_prefix(prefix)
                            .and_then(|t| t.strip_suffix(suffix))
                        && adjusted.iter().all(|&v| {
                            (self.start..=self.start + middle.chars().count()).contains(&v)
                        })
                    {
                        self.history.add_undo(&before);
                        let _ = doc.edit(doc.revision(), |s| *s = next);
                        self.selection = adjusted.map(|v| v - self.start);
                        self.history
                            .add_undo(&(cursor(self.selection), doc.text().to_owned()));
                        page = presentation.projection(doc);
                        self.message = None;
                        self.suggestion = None;
                        self.refocus = true;
                        ui.ctx().request_repaint();
                    }
                }
            }
            if let Some(msg) = self.message {
                ui.weak(msg);
            } else if let Some(suggestion) = &self.suggestion
                && let Some(range) = suggestion.show(ui,id) {
                self.selection = range.map(|i| i - self.start);
                self.suggestion = None;
                self.refocus = true;
                expanded = true;
                ui.ctx().request_repaint();
            }
        });
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        if expanded || restore || revision != doc.revision() || state.cursor.char_range().is_none()
        {
            state.cursor.set_char_range(Some(cursor(self.selection)));
        }
        state.clear_undoer();
        state.store(ui.ctx(), id);
        let caret = std::cell::Cell::new(self.selection[1]);
        let mut buffer = PageBuffer {
            text: self.excerpt(&page).to_owned(),
            caret: &caret,
        };
        let prepare = |text: &str| {
            let mut edited = page.text.clone();
            edited.replace_range(self.prefix..edited.len() - self.suffix, text);
            FormattedEdit::prepare(&page, doc.text(), &edited, self.start + caret.get())
                .filter(|change| change.page.text == edited)
        };
        let mut prepared = None;
        let field = document_field(
            ui,
            id,
            &mut buffer,
            |ui, text, width| {
                let projected = if text.as_str() == self.excerpt(&page) {
                    Some(&page)
                } else {
                    prepared = prepare(text.as_str());
                    prepared.as_ref().map(|edit| &edit.page)
                };
                let galley = match projected {
                    Some(p) => layout_part(ui, p, width, text.as_str(), self.start),
                    None => logical::plain(ui, text, width, true),
                };
                logical::Prepared::document(ui, id, galley)
            },
            |field| {
                field
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0., 15. * size))
            },
        );
        let focused = field.response.response.labelled_by(label).has_focus();
        let mut accepted = true;
        if buffer.text != self.excerpt(&page) {
            let change = prepared
                .filter(|edit| {
                    edit.caret == self.start + caret.get()
                        && self.excerpt(&edit.page) == buffer.text
                })
                .or_else(|| prepare(&buffer.text));
            if let Some(change) = change {
                let _ = doc.edit(doc.revision(), |s| *s = change.source);
                page = change.page;
                presentation.cache = Some((doc.revision(), page.clone()));
                self.message = None;
            } else {
                accepted = false;
                self.message = Some("Show the full document to change this formatting");
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(cursor(self.selection)));
                state.store(ui.ctx(), id);
            }
            ui.ctx().request_repaint();
        }
        if accepted
            && !self.refocus
            && focused
            && let Some(range) = field.cursor_range
        {
            self.selection = indices(range);
        }
        if focused
            && let Some(suggestion) = &self.suggestion
            && suggestion.matches(id, doc.revision(), self.absolute())
        {
            suggestion.describe(ui.ctx(), id);
        }
        if revision != doc.revision() {
            self.history
                .feed_state(time, &(cursor(self.selection), doc.text().to_owned()));
        }
        let end = self.start + self.excerpt(&page).chars().count();
        (
            page.selection([self.start, end]),
            focused.then(|| page.selection(self.absolute())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_inside_focused_emphasis_paints_the_styled_edit_immediately() {
        let mut documents = Documents::new(Path::new("project"));
        let doc = documents.open(EditorFile {
            path: "draft.md".into(),
            contents: "前 **tide** 後".into(),
        });
        let mut presentation = Presentation::default();
        assert!(presentation.window(doc, [2, 4]).is_none());
        let mut window = presentation.window(doc, [4, 8]).unwrap();
        window.selection = [2; 2];
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        let family = egui::FontFamily::Name("SansBold".into());
        fonts.families.insert(
            family.clone(),
            fonts.families[&egui::FontFamily::Proportional].clone(),
        );
        ctx.set_fonts(fonts);
        let id = Id::new("first paint");
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.memory_mut(|m| m.request_focus(id));
                    window.edit(ui, &mut presentation, doc, id, id.with("label"), 19.);
                },
            );
            output.textures_delta.clear();
            output.shapes
        };
        frame(vec![]);
        let shapes = frame(vec![egui::Event::Text("x".into())]);
        assert_eq!(doc.text(), "前 **tixde** 後");
        assert!(
            shapes
                .iter()
                .any(|shape| matches!(&shape.shape, egui::Shape::Text(t)
            if t.galley.text()=="tixde" && t.galley.job.sections[0].format.font_id.family==family))
        );
    }

    #[test]
    fn focus_cannot_remove_emphasis_that_extends_beyond_the_passage() {
        let source = "前 **sea tide** 後";
        let mut documents = Documents::new(Path::new("project"));
        let doc = documents.open(EditorFile {
            path: "draft.md".into(),
            contents: source.into(),
        });
        let mut presentation = Presentation::default();
        let mut window = presentation.window(doc, [8, 12]).unwrap();
        assert_eq!(window.excerpt(&presentation.projection(doc)), "tide");
        window.selection = [4, 0];
        let ctx = egui::Context::default();
        let id = Id::new("focus boundary");
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::B,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.memory_mut(|m| m.request_focus(id));
            window.edit(ui, &mut presentation, doc, id, id.with("label"), 19.);
        });
        output.textures_delta.clear();
        assert!(window.message.is_some());
        assert_eq!(doc.text(), source);
    }

    #[test]
    fn focus_checklist_keeps_clipped_neighbours_and_consumes_repeat() {
        use crate::shortcut_tests::editor_chord;
        let source = "Before.\r\n\r\n**海** [café](map.md \"潮\")\r\n\r\nTail.";
        let mut documents = Documents::new(Path::new("project"));
        let doc = documents.open(EditorFile {
            path: "draft.md".into(),
            contents: source.into(),
        });
        let mut presentation = Presentation::default();
        let mut window = presentation
            .window(doc, [4, source.chars().count() - 3])
            .unwrap();
        let ctx = egui::Context::default();
        let id = Id::new("focus checklist");
        let mut frame = |selection, events| {
            window.selection = selection;
            window.refocus = true;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    window.edit(ui, &mut presentation, doc, id, id.with("label"), 19.);
                },
            );
            output.textures_delta.clear();
            doc.text().to_owned()
        };
        let chord = || editor_chord(Key::U, Modifiers::ALT);
        // Focus contains "re.\n\n海 café\n\nTa". Its middle row is complete.
        assert_eq!(frame([0, 3], chord()), source);
        assert_eq!(frame([15, 13], chord()), source);
        let mut events = chord();
        if let Some((index, mut held)) = events.iter().cloned().enumerate().find(|(_, e)| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::U,
                    pressed: true,
                    ..
                }
            )
        }) {
            if let egui::Event::Key { repeat, .. } = &mut held {
                *repeat = true;
            }
            events.insert(index + 1, held);
        } else {
            panic!("missing checklist input");
        }
        let checked = source.replace("**海**", "- [ ] **海**");
        assert_eq!(frame([11, 5], events), checked);
        assert_eq!(
            frame([13, 7], editor_chord(Key::Z, Modifiers::NONE)),
            source
        );
    }

    #[test]
    fn focus_nested_task_toggle_return_and_undo_preserve_parent_and_link() {
        use crate::shortcut_tests::editor_chord;
        let source =
            "- Parent\r\n  + [X] **Sea** [café](map.md \"潮\")\r\n  + Note\r\n\r\nTail.\r\n";
        let mut documents = Documents::new(Path::new("project"));
        let doc = documents.open(EditorFile {
            path: "draft.md".into(),
            contents: source.into(),
        });
        let mut presentation = Presentation::default();
        let raw_end = source.find("\r\n  + Note").expect("sibling");
        let mut window = presentation
            .window(doc, [10, source[..raw_end].chars().count()])
            .expect("focus window");
        window.selection = [12, 12];
        let ctx = egui::Context::default();
        let id = Id::new("nested task focus");
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.memory_mut(|m| m.request_focus(id));
                    window.edit(ui, &mut presentation, doc, id, id.with("label"), 19.);
                },
            );
            output.textures_delta.clear();
            doc.text().to_owned()
        };
        assert_eq!(frame(vec![]), source);
        let toggled = source.replace("[X]", "[ ]");
        assert_eq!(frame(editor_chord(Key::Enter, Modifiers::ALT)), toggled);
        let added = toggled.replace("  + Note", "  + [ ] \r\n  + Note");
        assert_eq!(
            frame(vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]),
            added
        );
        assert_eq!(frame(editor_chord(Key::Z, Modifiers::NONE)), toggled);
        assert_eq!(frame(editor_chord(Key::Z, Modifiers::NONE)), source);
    }

    #[test]
    fn recovery_shortcut_keeps_bounded_footnote_excerpt_until_explicit_expansion() {
        use crate::shortcut_tests::editor_chord;
        let source = "海[^1] and mist.\r\n\r\n[^1]: Café.\r\n";
        let changed = "**海[^1]** and mist.\r\n\r\n[^1]: Café.\r\n";
        for (end, excerpt) in [(4, "海[1"), (5, "海[1]")] {
            let mut documents = Documents::new(Path::new("project"));
            let doc = documents.open(EditorFile {
                path: "draft.md".into(),
                contents: source.into(),
            });
            let mut presentation = Presentation::default();
            let mut window = presentation.window(doc, [0, end]).unwrap();
            window.selection = [3, 0];
            let ctx = super::super::recovery::test_context();
            let id = Id::new("recovery footnote");
            let mut frame = |events, expected: &str| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        ui.memory_mut(|m| m.request_focus(id));
                        window.edit(ui, &mut presentation, doc, id, id.with("label"), 19.);
                    },
                );
                output.textures_delta.clear();
                assert_eq!(doc.text(), expected);
                assert_eq!(window.excerpt(&presentation.projection(doc)), excerpt);
                (window.selection, window.suggestion.is_some())
            };
            frame(vec![], source);
            assert_eq!(
                frame(editor_chord(Key::B, Modifiers::NONE), source),
                ([3, 0], true)
            );
            let expansion = frame(editor_chord(Key::Space, Modifiers::SHIFT), source);
            if end == 4 {
                assert_eq!(expansion, ([3, 0], true));
            } else {
                assert_eq!(expansion, ([4, 0], false));
                frame(editor_chord(Key::B, Modifiers::NONE), changed);
                frame(editor_chord(Key::Z, Modifiers::NONE), source);
                frame(editor_chord(Key::Z, Modifiers::SHIFT), changed);
            }
        }
    }
}
