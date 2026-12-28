//! An author explicitly previews route prose before sending it. This panel
//! never shares state with a reader or character question.
use super::*;
use qt_novel::{ROUTE_REVIEW_SYSTEM, ReviewDecision, ReviewMode, ReviewedFinding, RouteReview};
use std::sync::Arc;

pub(super) struct Panel {
    review: RouteReview,
    token: Arc<()>,
    stage: Stage,
}

enum Stage {
    Preview,
    Waiting,
    Results(Vec<ReviewedFinding>, usize),
}

impl Workspace {
    pub(super) fn choose_narrative(&self, w: &mut Window, cx: &mut Context<Self>) {
        let items = ReviewMode::ALL
            .into_iter()
            .map(|mode| PickerItem::new(mode.name(), format!("{} review", mode.name())))
            .collect();
        self.pick(
            "Author review · preview route before sending",
            items,
            |this, id, w, cx| {
                let Some(mode) = ReviewMode::ALL.into_iter().find(|m| m.name() == id) else {
                    return;
                };
                let Some(BookReport::Reader(p)) = &this.editor.novel.report else {
                    return;
                };
                let Some(route) = p.route.clone() else { return };
                let reader = p.reader.clone();
                this.reader_job(
                    move |root| reader.prepare_review(&root, &route, mode),
                    |this, result, w, cx| match result {
                        Ok(review) => {
                            if let Some(BookReport::Reader(p)) = &mut this.editor.novel.report {
                                p.narrative = Some(Panel {
                                    review,
                                    token: Arc::new(()),
                                    stage: Stage::Preview,
                                });
                            }
                        }
                        Err(e) => editor_error("Could not prepare review", &e, w, cx),
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        );
    }

    fn review_panel(&mut self) -> Option<&mut Panel> {
        let Some(BookReport::Reader(p)) = &mut self.editor.novel.report else {
            return None;
        };
        p.narrative.as_mut()
    }

    fn send_narrative(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel {
            review,
            token,
            stage: Stage::Preview,
        }) = self.review_panel()
        else {
            return;
        };
        let (review, token) = (review.clone(), token.clone());
        self.reader_job(
            move |root| {
                review.verify(&root)?;
                Ok(review)
            },
            move |this, result, w, cx| {
                let Some(panel) = this
                    .review_panel()
                    .filter(|p| Arc::ptr_eq(&token, &p.token))
                else {
                    return;
                };
                let review = match result {
                    Ok(r) => r,
                    Err(e) => return editor_error("Stale route", &e, w, cx),
                };
                panel.stage = Stage::Waiting;
                let request = this
                    .conversation
                    .isolated_completion(ROUTE_REVIEW_SYSTEM, review.prompt().to_owned());
                let root = this.cwd().to_path_buf();
                let runtime = this.engine.runtime_handle();
                cx.spawn_in(w, async move |this, cx| {
                    let result = async {
                        let reply = request?.await??;
                        runtime
                            .spawn_blocking(move || {
                                review.verify(&root)?;
                                review.parse(&reply)
                            })
                            .await?
                    }
                    .await;
                    let _ = this.update_in(cx, |this, w, cx| {
                        let Some(panel) = this
                            .review_panel()
                            .filter(|p| Arc::ptr_eq(&token, &p.token))
                        else {
                            return;
                        };
                        match result {
                            Ok(items) => panel.stage = Stage::Results(items, 0),
                            Err(e) => {
                                panel.stage = Stage::Preview;
                                editor_error("Route review failed", &e, w, cx);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            w,
            cx,
        )
    }

    fn propose_entry(&self, relationship: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(BookReport::Reader(p)) = &self.editor.novel.report else {
            return;
        };
        let Some(Panel {
            stage: Stage::Results(items, i),
            ..
        }) = &p.narrative
        else {
            return;
        };
        let Some(item) = items.get(*i).cloned() else {
            return;
        };
        let (title, fields) = if relationship {
            (
                "Propose a relationship for later approval",
                vec![
                    ("From ID", String::new()),
                    ("Relationship", String::new()),
                    ("To ID", String::new()),
                ],
            )
        } else {
            (
                "Propose a fact for later approval",
                vec![
                    ("Subject or @ID", String::new()),
                    ("Attribute", String::new()),
                    ("Claim", String::new()),
                ],
            )
        };
        self.form(
            title,
            fields,
            move |this, v, w, cx| {
                let decision = if relationship {
                    ReviewDecision::Relationship {
                        from: v[0].clone(),
                        label: v[1].clone(),
                        to: v[2].clone(),
                    }
                } else {
                    ReviewDecision::Fact {
                        subject: v[0].clone(),
                        attribute: v[1].clone(),
                        claim: v[2].clone(),
                    }
                };
                this.approve_finding(item.clone(), decision, w, cx);
            },
            w,
            cx,
        )
    }

    fn approve_finding(
        &mut self,
        item: ReviewedFinding,
        decision: ReviewDecision,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_saved(w, cx) {
            return;
        }
        let (path, message) = match decision {
            ReviewDecision::Replace => (
                PathBuf::from("manuscript").join(format!("{}.md", item.scene())),
                "Passage replaced. Reopen preview to review the new draft.",
            ),
            ReviewDecision::Fact { .. } => (
                "story/notes.json".into(),
                "Fact proposed. Use Review and approve story records.",
            ),
            ReviewDecision::Relationship { .. } => (
                "story/notes.json".into(),
                "Relationship proposed. Review it in the story bible.",
            ),
        };
        self.editor.novel.busy = true;
        self.editor_job(
            move |root| {
                qt_novel::with_book_lock(&root, |root| {
                    item.approve(root, decision)?;
                    Ok(std::fs::read_to_string(root.join(&path)).map(|text| (path, text)))
                })
            },
            move |this, result, w, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok(refresh) => {
                        if let Ok((path, text)) = refresh
                            && let Some(doc) = this
                                .editor
                                .tabs
                                .iter_mut()
                                .find(|d| d.path == path && !d.dirty && !d.saving)
                        {
                            doc.replace_from_disk(text, w, cx);
                        }
                        this.editor.novel.report = None;
                        this.reload_book(false, w, cx);
                        w.push_notification(Notification::info(message), cx);
                    }
                    Err(e) => editor_error("Could not approve finding", &e, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        )
    }

    pub(super) fn render_narrative(
        &self,
        panel: &Panel,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(
                Button::new("leave-review")
                    .small()
                    .label("Return to route")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(BookReport::Reader(p)) = &mut this.editor.novel.report {
                            p.narrative = None;
                        }
                        cx.notify();
                    })),
            )
            .child(format!("{} review", panel.review.mode().name()));
        let mut body = v_flex().gap_3();
        match &panel.stage {
            Stage::Preview => {
                bar = bar.child(
                    Button::new("send-review")
                        .small()
                        .primary()
                        .label("Send to selected model")
                        .disabled(self.editor.novel.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.send_narrative(w, cx))),
                );
                body = body
                    .child(
                        "This sends the visited prose and decisions below. The reply is advisory.",
                    )
                    .child(panel.review.preview().to_owned());
            }
            Stage::Waiting => {
                body = body.child("Review in progress… Returning to the route discards the reply.")
            }
            Stage::Results(items, i) => {
                if let Some(item) = items.get(*i) {
                    bar = bar.child(format!("Finding {} of {}", i + 1, items.len()));
                    for (label, delta) in [("Previous", -1isize), ("Next", 1)] {
                        if let Some(next) = i.checked_add_signed(delta).filter(|n| *n < items.len())
                        {
                            bar = bar.child(Button::new(label).small().label(label).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(Panel {
                                        stage: Stage::Results(items, i),
                                        ..
                                    }) = this.review_panel()
                                        && next < items.len()
                                    {
                                        *i = next;
                                        cx.notify();
                                    }
                                }),
                            ));
                        }
                    }
                    bar = bar.child(
                        Button::new("dismiss-finding")
                            .small()
                            .label("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Panel {
                                    stage: Stage::Results(items, i),
                                    ..
                                }) = this.review_panel()
                                    && *i < items.len()
                                {
                                    items.remove(*i);
                                    *i = (*i).min(items.len().saturating_sub(1));
                                    cx.notify();
                                }
                            })),
                    );
                    body = body.child(item.report());
                    if let Some(replacement) = item.replacement() {
                        body = body.child(
                            div()
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .p_3()
                                .child(if replacement.is_empty() {
                                    "Proposed deletion of the cited passage".to_owned()
                                } else {
                                    format!("Proposed replacement\n{replacement}")
                                }),
                        );
                        let finding = item.clone();
                        body = body.child(
                            Button::new("apply-passage")
                                .small()
                                .label(if replacement.is_empty() {
                                    "Approve and delete passage"
                                } else {
                                    "Approve and save replacement"
                                })
                                .disabled(self.editor.novel.busy)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.approve_finding(
                                        finding.clone(),
                                        ReviewDecision::Replace,
                                        w,
                                        cx,
                                    );
                                })),
                        );
                    }
                    body = body.child(h_flex().gap_2().flex_wrap().children(
                        [("Propose fact", false), ("Propose relationship", true)].map(
                            |(label, relationship)| {
                                Button::new(label)
                                    .small()
                                    .label(label)
                                    .disabled(self.editor.novel.busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.propose_entry(relationship, w, cx)
                                    }))
                            },
                        ),
                    ));
                } else {
                    body = body.child("No findings to review.");
                }
            }
        }
        v_flex().size_full().min_h_0().gap_3().child(bar).child(
            div()
                .id("narrative-report")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .child(body),
        )
    }
}
