use super::*;
use qt_novel::{EditorialComment, FeedbackStatus};

impl Workspace {
    pub(super) fn write_feedback(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.form(
            "Comment on a reader edition",
            vec![
                ("Edition folder", "reader-package".into()),
                ("Comment ID", String::new()),
                ("Scene ID", String::new()),
                ("Exact quote", String::new()),
                ("Comment", String::new()),
                ("New JSON file", "feedback.json".into()),
            ],
            |this, v, w, cx| {
                this.book_job(
                    move |root| {
                        let item = EditorialComment {
                            id: v[1].trim().into(),
                            scene: v[2].trim().into(),
                            quote: v[3].clone(),
                            comment: v[4].clone(),
                        };
                        let out = root.join(v[5].trim());
                        qt_novel::export_feedback(&root.join(v[0].trim()), vec![item], &out)?;
                        Ok(format!("Feedback saved to {}", out.display()))
                    },
                    false,
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    pub(super) fn import_feedback(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.form(
            "Verify feedback against its original edition",
            vec![
                ("Stable story ID", String::new()),
                ("Edition folder", "reader-package".into()),
                ("Feedback file", "feedback.json".into()),
            ],
            |this, v, w, cx| {
                this.open_feedback(
                    move |root| {
                        let added = qt_novel::import_feedback(
                            root,
                            v[0].trim(),
                            &root.join(v[1].trim()),
                            &root.join(v[2].trim()),
                        )?;
                        Ok(Some(format!("{added} new comments imported.")))
                    },
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    pub(super) fn open_feedback(
        &mut self,
        work: impl FnOnce(&Path) -> Result<Option<String>> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(w, cx) {
            return;
        }
        self.editor.novel.busy = true;
        self.editor_job(
            move |root| {
                qt_novel::with_book_lock(&root, |root| {
                    let message = work(root)?;
                    Ok((message, qt_novel::review_feedback(root)?))
                })
            },
            |this, result, w, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok((_, items)) if items.is_empty() => {
                        this.editor.novel.report = None;
                        w.push_notification(Notification::info("No editorial feedback yet."), cx);
                    }
                    Ok((message, items)) => {
                        if let Some(message) = message {
                            w.push_notification(Notification::info(message), cx);
                        }
                        let index = match &this.editor.novel.report {
                            Some(BookReport::Feedback(old, i)) => old
                                .get(*i)
                                .and_then(|shown| items.iter().position(|r| r.id() == shown.id()))
                                .unwrap_or_default(),
                            _ => 0,
                        };
                        this.editor.novel.report = Some(BookReport::Feedback(items, index));
                    }
                    Err(e) => editor_error("Editorial feedback", &e, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        )
    }

    pub(in crate::workspace::editor::novel) fn feedback_toolbar(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = h_flex().gap_1().flex_wrap().items_center();
        let Some(BookReport::Feedback(items, index)) = &self.editor.novel.report else {
            return bar;
        };
        bar = bar.child(format!("{} of {}", index + 1, items.len()));
        for (label, delta) in [("Previous", -1isize), ("Next", 1)] {
            if let Some(next) = index.checked_add_signed(delta).filter(|n| *n < items.len()) {
                bar = bar.child(
                    Button::new(label)
                        .small()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(BookReport::Feedback(items, index)) =
                                &mut this.editor.novel.report
                                && next < items.len()
                            {
                                *index = next;
                                cx.notify();
                            }
                        })),
                );
            }
        }
        for (label, status) in [
            ("Mark addressed", FeedbackStatus::Addressed),
            ("Dismiss", FeedbackStatus::Dismissed),
            ("Reopen", FeedbackStatus::Pending),
        ] {
            if status == items[*index].status() {
                continue;
            }
            bar = bar.child(
                Button::new(label)
                    .small()
                    .label(label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(BookReport::Feedback(items, index)) = &this.editor.novel.report
                        else {
                            return;
                        };
                        let shown = items[*index].clone();
                        this.open_feedback(
                            move |root| {
                                qt_novel::decide_feedback(root, &shown, status)?;
                                Ok(None)
                            },
                            w,
                            cx,
                        )
                    })),
            );
        }
        bar
    }
}
