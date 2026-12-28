use super::*;

impl Workspace {
    pub(in crate::workspace::editor) fn render_workshop(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.editor.novel.focus;
        let scene = self.current_scene();
        let prose = self
            .editor
            .current()
            .filter(|doc| self.is_prose(&doc.path) && self.editor.review.is_none());
        let compact = self.editor.view == View::Split;
        let compare_tip = "Compare the last reply with the selected text or whole file";
        h_flex()
            .gap_1()
            .flex_wrap()
            .when(self.editor.novel.book.is_some(), |bar| {
                bar.child(
                    Button::new("scene-info")
                        .icon(Glyph::List)
                        .tooltip("Scene details")
                        .when(!compact, |btn| btn.label("Details"))
                        .small()
                        .ghost()
                        .disabled(scene.is_none())
                        .on_click(cx.listener(|this, _, w, cx| this.scene_details(w, cx))),
                )
            })
            .child(
                Button::new("writing-mode")
                    .icon(Glyph::Sparkles)
                    .label("Writing assistant")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|this, _, w, cx| this.choose_mode(w, cx))),
            )
            .child(
                Button::new("review-prose")
                    .icon(Glyph::FileDiff)
                    .when(!compact, |btn| btn.label("Review reply"))
                    .small()
                    .ghost()
                    .tooltip(compare_tip)
                    .disabled(prose.is_none() || self.conversation.is_running())
                    .on_click(cx.listener(|this, _, w, cx| this.review_reply(w, cx))),
            )
            .child(
                Button::new("focus")
                    .icon(if focused {
                        Glyph::Minimize
                    } else {
                        Glyph::Maximize
                    })
                    .tooltip(if focused { "Exit focus" } else { "Focus" })
                    .small()
                    .ghost()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.toggle_focus(w, cx);
                    })),
            )
            .child(
                Button::new("prose-width")
                    .icon(Glyph::ArrowLeftRight)
                    .disabled(prose.is_none())
                    .tooltip(if self.editor.novel.wide {
                        "Narrow"
                    } else {
                        "Widen"
                    })
                    .small()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor.novel.wide = !this.editor.novel.wide;
                        cx.notify();
                    })),
            )
            .children(prose.map(|doc| div().text_xs().child(word_label(doc.words(cx)))))
    }

    pub(super) fn toggle_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let focused = self.editor.novel.focus;
        self.editor.novel.focus = !focused;
        if (!focused && self.sidebar_open)
            || (focused && self.editor.novel.restore_sidebar && !self.sidebar_open)
        {
            self.editor.novel.restore_sidebar = !focused && self.sidebar_open;
            cx.emit(crate::workspace::WorkspaceEvent::ToggleSidebar);
        }
        self.set_project_view(View::Editor, w, cx);
    }

    fn choose_mode(&self, w: &mut Window, cx: &mut Context<Self>) {
        let items = MODES
            .iter()
            .map(|(mode, prompt)| PickerItem::new(*mode, *mode).detail(*prompt))
            .collect();
        self.pick(
            "Writing assistant",
            items,
            |this, mode, w, cx| {
                let Some((_, prompt)) = MODES.iter().find(|(name, _)| *name == mode) else {
                    return;
                };
                let mut text = prompt.to_string();
                if let Some(scene) = this.current_scene() {
                    text.push_str(&format!(
                        "\nScene {} · {} · POV {} · Day {} · {}\n{}",
                        scene.id, scene.title, scene.pov, scene.day, scene.location, scene.summary
                    ));
                }
                let draft = this.composer_text(cx);
                text.push_str("\n\n");
                text.push_str(&draft);
                if let Some(doc) = this.editor.current() {
                    let input = doc.input.read(cx);
                    let selection = input.selected_value();
                    let size = if selection.is_empty() {
                        input.value().len()
                    } else {
                        selection.len()
                    };
                    if size > CONTEXT_LIMIT {
                        w.push_notification(
                            Notification::warning("Select a passage of up to 64 KiB first."),
                            cx,
                        );
                        return;
                    }
                    this.add_editor_context(w, cx);
                } else {
                    this.set_project_view(View::Split, w, cx);
                }
                this.set_composer(&text, w, cx);
            },
            w,
            cx,
        )
    }

    fn review_reply(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.editor.current() else {
            return;
        };
        let messages = self.conversation.messages();
        let Some(qt_core::message::Message::Assistant(reply)) = messages.last() else {
            w.push_notification(
                Notification::warning("Wait for an assistant reply containing replacement prose."),
                cx,
            );
            return;
        };
        let after = reply.text();
        let input = doc.input.clone();
        let state = input.read(cx);
        let expected = state.value().to_string();
        let mut range = state.selected_range();
        if range.is_empty() {
            range = 0..expected.len();
        }
        if range.len() > CONTEXT_LIMIT || after.is_empty() || after.len() > CONTEXT_LIMIT {
            w.push_notification(
                Notification::warning(
                    "Review requires a nonempty reply and passages up to 64 KiB.",
                ),
                cx,
            );
            return;
        }
        self.editor.novel.review_generation += 1;
        let generation = self.editor.novel.review_generation;
        self.editor_job(
            move |_| {
                let mut changes = qt_novel::suggestions(&expected[range.clone()], &after);
                for edit in &mut changes {
                    edit.range.start += range.start;
                    edit.range.end += range.start;
                }
                Ok((expected, changes))
            },
            move |this, result, w, cx| {
                // Ignore a comparison superseded by another request or a mode change.
                if generation != this.editor.novel.review_generation
                    || this.editor.current().is_none_or(|doc| doc.input != input)
                {
                    return;
                }
                match result {
                    Ok((_, changes)) if changes.is_empty() => {
                        w.push_notification(Notification::info("No differences."), cx);
                    }
                    Ok((expected, changes)) => {
                        this.editor.novel.review = Some(Revision {
                            input,
                            expected,
                            changes,
                        });
                        this.highlight_change(w, cx);
                    }
                    Err(err) => editor_error("Could not compare reply", &err, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        )
    }

    fn highlight_change(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rev) = self.editor.novel.review.as_ref() else {
            return;
        };
        if rev.input.read(cx).value().as_ref() != rev.expected {
            self.editor.novel.review = None;
            w.push_notification(
                Notification::warning("The text changed. Compare again to continue."),
                cx,
            );
        } else if let Some(edit) = rev.changes.last() {
            rev.input
                .update(cx, |s, cx| s.set_selected_range(edit.range.clone(), cx));
        } else {
            self.editor.novel.review = None;
        }
        cx.notify();
    }

    fn decide_change(&mut self, accept: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.highlight_change(w, cx);
        let Some(rev) = self.editor.novel.review.as_mut() else {
            return;
        };
        let Some(edit) = rev.changes.pop() else {
            return;
        };
        if accept && let Some(doc) = self.editor.tabs.iter_mut().find(|d| d.input == rev.input) {
            rev.expected
                .replace_range(edit.range.clone(), &edit.replacement);
            rev.input.update(cx, |s, cx| {
                s.set_selected_range(edit.range, cx);
                s.replace(edit.replacement, w, cx);
            });
            doc.revision = doc.revision.wrapping_add(1);
            doc.dirty = rev.input.read(cx).value().as_ref() != doc.baseline;
        }
        self.highlight_change(w, cx);
    }

    pub(in crate::workspace::editor) fn render_word_review(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(rev) = self
            .editor
            .novel
            .review
            .as_ref()
            .filter(|r| self.editor.current().is_some_and(|d| d.input == r.input))
        else {
            return div().into_any_element();
        };
        let Some(edit) = rev.changes.last() else {
            return div().into_any_element();
        };
        let old = &rev.expected[edit.range.clone()];
        let text = format!(
            "{} left   {old:?}  →  {:?}",
            rev.changes.len(),
            edit.replacement
        );
        v_flex()
            .gap_1()
            .px_2()
            .py_1()
            .flex_none()
            .child(
                div()
                    .id("prose-diff")
                    .max_h(px(140.))
                    .overflow_y_scroll()
                    .text_sm()
                    .child(text),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("accept-edit").small().label("Accept").on_click(
                            cx.listener(|this, _, w, cx| this.decide_change(true, w, cx)),
                        ),
                    )
                    .child(
                        Button::new("reject-edit").small().label("Reject").on_click(
                            cx.listener(|this, _, w, cx| this.decide_change(false, w, cx)),
                        ),
                    )
                    .child(
                        Button::new("end-review")
                            .small()
                            .ghost()
                            .label("Stop review")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.novel.review = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}
