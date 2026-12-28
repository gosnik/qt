use super::*;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use qt_novel::{Reader, ReaderPage, ReadingRoute, Viewpoint};

mod narrative;

struct Report {
    text: String,
    viewpoint: Option<Viewpoint>,
    answer: Option<String>,
    review: Option<String>,
    waiting: Option<ReportTask>,
    token: std::sync::Arc<()>,
}

#[derive(Clone, Copy, PartialEq)]
enum ReportTask {
    Question,
    Review,
}

enum Action {
    Save(String),
    Inspect(Viewpoint),
    Author,
    Compare(Viewpoint),
}

use qt_novel::{CONTINUITY_REVIEW_SYSTEM, QUESTION_SYSTEM};

/// Ephemeral UI state for a saved, read-only manuscript preview.
pub(in crate::workspace::editor) struct Preview {
    reader: std::sync::Arc<Reader>,
    narrative: Option<narrative::Panel>,
    page: ReaderPage,
    route: Option<ReadingRoute>,
    knowledge: Option<Report>,
    markdown: Entity<TextViewState>,
}

impl Preview {
    fn new(reader: Reader, route: Option<ReadingRoute>, cx: &mut Context<Workspace>) -> Self {
        let page = route
            .as_ref()
            .map_or_else(|| reader.start(), |r| reader.route_page(r));
        let markdown = markdown_state(&page, cx);
        Self {
            reader: reader.into(),
            narrative: None,
            page,
            route,
            knowledge: None,
            markdown,
        }
    }

    fn replace_page(&mut self, page: ReaderPage, cx: &mut Context<Workspace>) {
        self.markdown = markdown_state(&page, cx);
        self.page = page;
        self.knowledge = None;
    }
}

fn markdown_state(page: &ReaderPage, cx: &mut Context<Workspace>) -> Entity<TextViewState> {
    let text = match page {
        ReaderPage::Scene { markdown, .. } => markdown.clone(),
        ReaderPage::MissingScene { id } => {
            format!("# Missing scene\n\nThis route refers to saved scene `{id}`, which no longer exists.")
        }
        ReaderPage::MissingEntry => {
            "# No reading entry\n\nThe story graph has no entry scene. Set one in Story graph before previewing it.".into()
        }
    };
    cx.new(|cx| TextViewState::markdown(&text, cx).selectable(true))
}

impl Workspace {
    pub(in crate::workspace::editor::novel) fn start_reader(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_route(None, window, cx);
    }

    // Opening a large book can outlive the report or draft that requested it.
    fn reader_job<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(PathBuf) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(window, cx) {
            return;
        }
        let origin = |this: &Self| {
            let report = this.editor.novel.report.as_ref();
            let page = match report {
                Some(BookReport::Reader(preview)) => Some(preview.markdown.entity_id()),
                _ => None,
            };
            (
                this.editor.novel.generation,
                this.editor.selected.clone(),
                report.map(std::mem::discriminant),
                page,
            )
        };
        let expected = origin(self);
        self.editor.novel.busy = true;
        self.editor_job(
            work,
            move |this, result, window, cx| {
                this.editor.novel.busy = false;
                if origin(this) == expected && !this.editor.busy_or_dirty() {
                    done(this, result, window, cx);
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn open_route(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_job(
            move |root| match name {
                Some(name) => {
                    Reader::resume(&root, &name).map(|(reader, route)| (reader, Some(route)))
                }
                None => Reader::load(&root).map(|reader| {
                    let route = reader.route();
                    (reader, route)
                }),
            },
            |this, result, window, cx| match result {
                Ok((reader, route)) => {
                    this.editor.novel.report = Some(BookReport::Reader(Box::new(Preview::new(
                        reader, route, cx,
                    ))));
                }
                Err(error) => editor_error("Could not start reader preview", &error, window, cx),
            },
            window,
            cx,
        );
    }

    pub(super) fn resume_reader(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.reader_job(
            |root| ReadingRoute::names(&root),
            |this, result, w, cx| match result {
                Ok(names) if names.is_empty() => {
                    w.push_notification(
                        Notification::info(
                            "No saved routes yet. Use Save route in Reader preview.",
                        ),
                        cx,
                    );
                }
                Ok(names) => this.pick(
                    "Resume reading route",
                    names
                        .into_iter()
                        .map(|name| PickerItem::new(name.clone(), name))
                        .collect(),
                    |this, name, w, cx| this.open_route(Some(name), w, cx),
                    w,
                    cx,
                ),
                Err(error) => editor_error("Could not list reading routes", &error, w, cx),
            },
            w,
            cx,
        );
    }

    fn continuity_menu(&self, w: &mut Window, cx: &mut Context<Self>) {
        let items = [
            ("reader", "Reader discoveries"),
            ("character", "Character knowledge"),
            (
                "author",
                "Author · Route state, truths, beliefs and secrets",
            ),
            (
                "compare-reader",
                "Author · Compare reader discoveries across routes (spoilers)",
            ),
            (
                "compare-character",
                "Author · Compare character knowledge across routes (spoilers)",
            ),
        ]
        .into_iter()
        .map(|(id, label)| PickerItem::new(id, label))
        .collect();
        self.pick(
            "Route continuity",
            items,
            |this, id, w, cx| match id.as_str() {
                "reader" => this.route_action(Action::Inspect(Viewpoint::Reader), w, cx),
                "author" => this.route_action(Action::Author, w, cx),
                "compare-reader" => this.route_action(Action::Compare(Viewpoint::Reader), w, cx),
                _ => this.form(
                    "Character knowledge",
                    vec![("Name or @ID", String::new())],
                    move |this, v, w, cx| {
                        let who = Viewpoint::Character(v[0].trim().to_owned());
                        this.route_action(
                            if id == "character" {
                                Action::Inspect(who)
                            } else {
                                Action::Compare(who)
                            },
                            w,
                            cx,
                        )
                    },
                    w,
                    cx,
                ),
            },
            w,
            cx,
        );
    }

    fn export_current_route(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(preview)) = &self.editor.novel.report else {
            return;
        };
        let Some(route) = preview.route.clone() else {
            return;
        };
        self.form(
            "Export this route through the current scene",
            vec![("New file", "route.md".into())],
            move |this, values, w, cx| {
                let route = route.clone();
                this.book_job(
                    move |root| {
                        let path = root.join(values[0].trim());
                        qt_novel::export_route_markdown(root, &route, &path)?;
                        Ok(format!("Exported route to {}", path.display()))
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

    fn route_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(preview)) = &self.editor.novel.report else {
            return;
        };
        let Some(route) = preview.route.clone() else {
            return;
        };
        self.reader_job(
            move |root| {
                let (text, viewpoint) = match action {
                    Action::Save(name) => {
                        route.save(&root, &name)?;
                        return Ok(None);
                    }
                    Action::Inspect(who) => (route.viewpoint(&root, &who)?, Some(who)),
                    Action::Author => (route.author_report(&root)?, None),
                    Action::Compare(who) => (route.compare(&root, &who)?, None),
                };
                Ok(Some(Report {
                    text,
                    viewpoint,
                    answer: None,
                    review: None,
                    waiting: None,
                    token: std::sync::Arc::new(()),
                }))
            },
            |this, result, w, cx| match result {
                Ok(None) => {
                    w.push_notification(Notification::info("Reading route saved."), cx);
                }
                Ok(Some(report)) => {
                    if let Some(BookReport::Reader(preview)) = &mut this.editor.novel.report {
                        preview.knowledge = Some(report);
                    }
                }
                Err(e) => editor_error("Reading route", &e, w, cx),
            },
            w,
            cx,
        );
    }

    fn ask_viewpoint(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.form(
            "Send this viewpoint and question to the selected model",
            vec![("Question", String::new())],
            |this, mut v, w, cx| this.request_viewpoint(Some(v.remove(0)), w, cx),
            w,
            cx,
        );
    }

    fn request_viewpoint(
        &mut self,
        question: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(BookReport::Reader(preview)) = &self.editor.novel.report else {
            return;
        };
        let Some(route) = preview.route.clone() else {
            return;
        };
        let Some(Report {
            text,
            viewpoint: Some(who),
            waiting: None,
            token,
            ..
        }) = &preview.knowledge
        else {
            return;
        };
        // A recreated report can show identical evidence on the same page.
        let (shown, who, token) = (text.clone(), who.clone(), token.clone());
        let (task, system) = if question.is_some() {
            (ReportTask::Question, QUESTION_SYSTEM)
        } else {
            (ReportTask::Review, CONTINUITY_REVIEW_SYSTEM)
        };
        self.reader_job(
            move |root| match question {
                Some(q) => route.assistant_prompt(&root, &who, &shown, &q),
                None => route.continuity_review_prompt(&root, &who, &shown),
            },
            move |this, result, w, cx| {
                let Some(BookReport::Reader(preview)) = &mut this.editor.novel.report else {
                    return;
                };
                let Some(report) = &mut preview.knowledge else {
                    return;
                };
                if !std::sync::Arc::ptr_eq(&report.token, &token) || report.waiting.is_some() {
                    return;
                }
                let request = match result
                    .and_then(|prompt| this.conversation.isolated_completion(system, prompt))
                {
                    Ok(run) => run,
                    Err(e) => {
                        return editor_error("Could not start viewpoint request", &e, w, cx);
                    }
                };
                report.waiting = Some(task);
                cx.spawn_in(w, async move |this, cx| {
                    let result = request.await.map_err(anyhow::Error::from).and_then(|r| r);
                    let _ = this.update_in(cx, |this, w, cx| {
                        let Some(BookReport::Reader(preview)) = &mut this.editor.novel.report
                        else {
                            return;
                        };
                        let Some(report) = &mut preview.knowledge else {
                            return;
                        };
                        if !std::sync::Arc::ptr_eq(&report.token, &token) {
                            return;
                        }
                        report.waiting = None;
                        match result {
                            Ok(answer) if task == ReportTask::Question => {
                                report.answer = Some(answer)
                            }
                            Ok(reply) => {
                                if let Some(route) = &preview.route {
                                    match route.checked_continuity_review(&report.text, &reply) {
                                        Ok(review) => report.review = Some(review),
                                        Err(e) => {
                                            editor_error("Invalid continuity review", &e, w, cx)
                                        }
                                    }
                                }
                            }
                            Err(e) => editor_error("Viewpoint request failed", &e, w, cx),
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            w,
            cx,
        );
    }

    pub(in crate::workspace::editor::novel) fn render_reader(
        &self,
        preview: &Preview,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if let Some(panel) = &preview.narrative {
            return self.render_narrative(panel, cx).into_any_element();
        }
        let (title, choices, ending, dead_end, blocked) = match &preview.page {
            ReaderPage::Scene {
                title,
                choices,
                ending,
                dead_end,
                blocked,
                ..
            } => (title.clone(), choices.clone(), *ending, *dead_end, *blocked),
            ReaderPage::MissingScene { id } => {
                (format!("Missing scene: {id}"), Vec::new(), false, false, 0)
            }
            ReaderPage::MissingEntry => ("Reader preview".into(), Vec::new(), false, false, 0),
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(title)
                    .child(
                        Button::new("reader-back")
                            .label("Back")
                            .small()
                            .ghost()
                            .disabled(preview.route.as_ref().is_none_or(|r| r.len_steps() == 0))
                            .on_click(cx.listener(|this, _, _, cx| this.reader_back(cx))),
                    )
                    .child(
                        Button::new("reader-restart")
                            .label("Restart")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.reader_restart(cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("save-route")
                            .small()
                            .label("Save route")
                            .disabled(!matches!(preview.page, ReaderPage::Scene { .. }))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.form(
                                    "Save reading route",
                                    vec![("New route name", String::new())],
                                    |this, v, w, cx| {
                                        this.route_action(Action::Save(v[0].clone()), w, cx)
                                    },
                                    w,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        Button::new("resume-route")
                            .small()
                            .label("Resume route")
                            .on_click(cx.listener(|this, _, w, cx| this.resume_reader(w, cx))),
                    )
                    .child(
                        Button::new("route-export")
                            .small()
                            .label("Export route")
                            .disabled(!matches!(preview.page, ReaderPage::Scene { .. }))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.export_current_route(w, cx)),
                            ),
                    )
                    .child(
                        Button::new("route-knowledge")
                            .small()
                            .label(if preview.knowledge.is_some() {
                                "Show prose"
                            } else {
                                "Continuity"
                            })
                            .disabled(
                                !matches!(preview.page, ReaderPage::Scene { .. })
                                    || self.editor.novel.busy,
                            )
                            .on_click(cx.listener(|this, _, w, cx| {
                                if let Some(BookReport::Reader(preview)) =
                                    &mut this.editor.novel.report
                                    && preview.knowledge.take().is_some()
                                {
                                    preview.markdown = markdown_state(&preview.page, cx);
                                    cx.notify();
                                    return;
                                }
                                this.continuity_menu(w, cx)
                            })),
                    )
                    .when(
                        preview.knowledge.is_none()
                            && matches!(preview.page, ReaderPage::Scene { .. }),
                        |el| {
                            el.child(
                                Button::new("author-review")
                                    .small()
                                    .label("Review route")
                                    .disabled(self.editor.novel.busy)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.choose_narrative(w, cx)),
                                    ),
                            )
                        },
                    )
                    .when_some(
                        preview.knowledge.as_ref().filter(|r| r.viewpoint.is_some()),
                        |el, r| {
                            el.child(
                                Button::new("review-continuity")
                                    .small()
                                    .label(if r.waiting == Some(ReportTask::Review) {
                                        "Reviewing…"
                                    } else {
                                        "Review continuity"
                                    })
                                    .disabled(r.waiting.is_some() || self.editor.novel.busy)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.request_viewpoint(None, w, cx)
                                    })),
                            )
                            .child(
                                Button::new("ask-viewpoint")
                                    .small()
                                    .label(if r.waiting == Some(ReportTask::Question) {
                                        "Asking…"
                                    } else {
                                        "Ask assistant"
                                    })
                                    .disabled(r.waiting.is_some() || self.editor.novel.busy)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.ask_viewpoint(w, cx)),
                                    ),
                            )
                        },
                    ),
            )
            .map(|el| {
                if let Some(report) = &preview.knowledge {
                    el.child(
                        div()
                            .id(("route-report", preview.markdown.entity_id()))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(report.text.clone())
                            .when_some(report.answer.clone(), |el, answer| {
                                el.child(div().mt_3().child(format!("Assistant\n{answer}")))
                            })
                            .when_some(report.review.clone(), |el, review| {
                                el.child(div().mt_3().child(format!("Continuity review\n{review}")))
                            }),
                    )
                } else {
                    el.child(
                        div()
                            .id(("reader-markdown", preview.markdown.entity_id()))
                            .flex_1()
                            .min_h_0()
                            .child(
                                TextView::new(&preview.markdown)
                                    .scrollable(true)
                                    .link(|_, _| None)
                                    .image_source(|_| {
                                        ImageSource::Custom(std::sync::Arc::new(|_, _| None))
                                    }),
                            ),
                    )
                }
            })
            .when(blocked > 0, |el| {
                el.child(div().text_sm().text_color(cx.theme().warning).child(
                    if choices.is_empty() {
                        "All choices are locked. Go back to look for another path."
                    } else {
                        "Some choices are locked on this route."
                    },
                ))
            })
            .when(dead_end, |el| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .child("This branch stops here without being marked as an ending."),
                )
            })
            .when(ending && choices.is_empty(), |el| {
                el.child(div().text_sm().child("End of this route."))
            })
            .when(!choices.is_empty(), |el| {
                el.child(h_flex().gap_2().flex_wrap().children(
                    choices.into_iter().enumerate().map(|(index, choice)| {
                        Button::new(("reader-choice", index))
                            .label(choice.label)
                            .small()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.reader_follow(index, cx)),
                            )
                    }),
                ))
            })
            .into_any_element()
    }

    fn reader_follow(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(preview)) = &mut self.editor.novel.report else {
            return;
        };
        let (Some(route), ReaderPage::Scene { choices, .. }) = (&mut preview.route, &preview.page)
        else {
            return;
        };
        let Some(choice) = choices.get(index) else {
            return;
        };
        route.follow(choice);
        let page = preview.reader.route_page(route);
        preview.replace_page(page, cx);
        cx.notify();
    }

    fn reader_back(&mut self, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(preview)) = &mut self.editor.novel.report else {
            return;
        };
        let Some(route) = &mut preview.route else {
            return;
        };
        route.back();
        let page = preview.reader.route_page(route);
        preview.replace_page(page, cx);
        cx.notify();
    }

    fn reader_restart(&mut self, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(preview)) = &mut self.editor.novel.report else {
            return;
        };
        preview.route = preview.reader.route();
        let page = preview
            .route
            .as_ref()
            .map_or_else(|| preview.reader.start(), |r| preview.reader.route_page(r));
        preview.replace_page(page, cx);
        cx.notify();
    }
}
