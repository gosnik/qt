use super::*;
use qt_novel::{Bible, BibleChange, Evidence, Standing};
use std::sync::Arc;

const NOTES: &str = "story/notes.json";

fn evidence(sources: &[Evidence]) -> String {
    sources
        .iter()
        .map(|source| {
            if source.quote.is_empty() {
                source.scene.clone()
            } else {
                format!("{}  “{}”", source.scene, source.quote)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Workspace {
    pub(super) fn open_bible(&mut self, page: BiblePage, w: &mut Window, cx: &mut Context<Self>) {
        if !self.require_saved(w, cx) {
            return;
        }
        self.editor.novel.busy = true;
        self.editor_job(
            |root| Bible::parse(EditorFiles::open(root)?.load(NOTES)?.contents),
            move |this, result, w, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok(bible) => {
                        let page = match page {
                            BiblePage::Profile(ref id) if !bible.entries.contains_key(id) => {
                                BiblePage::Directory
                            }
                            other => other,
                        };
                        this.editor.novel.report = Some(BookReport::Bible(Arc::new(bible), page));
                    }
                    Err(err) => editor_error("Cannot load story bible", &err, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        );
    }

    fn save_bible(
        &mut self,
        bible: Arc<Bible>,
        change: BibleChange,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.book_job(
            move |root| {
                let after = bible.changed(change)?;
                EditorFiles::open(root)?.save(NOTES, bible.original(), &after)?;
                Ok("Story bible updated".into())
            },
            false,
            w,
            cx,
        );
    }

    fn bible_nav(
        &self,
        id: impl Into<ElementId>,
        title: String,
        page: BiblePage,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .small()
            .label(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(BookReport::Bible(_, current)) = &mut this.editor.novel.report {
                    *current = page.clone();
                    cx.notify();
                }
            }))
    }

    pub(in crate::workspace::editor::novel) fn render_bible(
        &self,
        bible: &Arc<Bible>,
        page: &BiblePage,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let count = bible
            .links
            .iter()
            .filter(|l| l.state == Standing::Proposed)
            .count();
        let mut view = v_flex().gap_3().w_full().child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(self.bible_nav("directory", "Story bible".into(), BiblePage::Directory, cx))
                .child(self.bible_nav(
                    "review-links",
                    format!("Review relationships ({count})"),
                    BiblePage::Review,
                    cx,
                ))
                .child(
                    Button::new("refresh-bible")
                        .small()
                        .ghost()
                        .label("Refresh")
                        .on_click(cx.listener({
                            let page = page.clone();
                            move |this, _, w, cx| this.open_bible(page.clone(), w, cx)
                        })),
                ),
        );
        match page {
            BiblePage::Directory => {
                if bible.entries.is_empty() {
                    view = view
                        .child("Select a passage and choose Add bible entry from the Novel menu.");
                }
                for (i, entry) in bible.entries.values().enumerate() {
                    view = view.child(
                        h_flex()
                            .gap_2()
                            .child(self.bible_nav(
                                ("entry", i),
                                format!("{}  @{}", entry.name, entry.id),
                                BiblePage::Profile(entry.id.clone()),
                                cx,
                            ))
                            .child(div().text_sm().text_color(muted).child(entry.kind.clone())),
                    );
                }
            }
            BiblePage::Profile(id) => {
                if let Some(entry) = bible.entries.get(id) {
                    let snapshot = bible.clone();
                    let id = id.clone();
                    view = view
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_lg().child(format!(
                                    "{}  ·  {}  ·  @{}",
                                    entry.name, entry.kind, id
                                )))
                                .child(
                                    Button::new("edit-profile")
                                        .small()
                                        .label("Edit profile")
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            let Some(entry) = snapshot.entries.get(&id) else {
                                                return;
                                            };
                                            let (snapshot, id) = (snapshot.clone(), id.clone());
                                            this.form(
                                                "Edit profile",
                                                vec![
                                                    ("Name", entry.name.clone()),
                                                    ("Description", entry.description.clone()),
                                                ],
                                                move |this, v, w, cx| {
                                                    this.save_bible(
                                                        snapshot.clone(),
                                                        BibleChange::Entry {
                                                            id: id.clone(),
                                                            name: v[0].clone(),
                                                            description: v[1].clone(),
                                                        },
                                                        w,
                                                        cx,
                                                    )
                                                },
                                                w,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(entry.description.clone())
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(evidence(&entry.sources)),
                        );
                }
            }
            BiblePage::Review => {
                view = view.child(if count == 0 {
                    "No relationships awaiting review."
                } else {
                    "Check the evidence before approving each relationship."
                });
            }
        }
        for (index, link) in bible.links.iter().enumerate() {
            let direction = match page {
                BiblePage::Profile(id) if id == &link.from => "Outgoing",
                BiblePage::Profile(id) if id == &link.to => "Incoming",
                BiblePage::Profile(_) => continue,
                BiblePage::Review if link.state != Standing::Proposed => continue,
                _ => "Relationship",
            };
            let endpoint = |side: &'static str, id: &String, cx: &mut Context<Self>| {
                self.bible_nav(
                    (side, index),
                    format!("{}  @{}", bible.entries[id].name, id),
                    BiblePage::Profile(id.clone()),
                    cx,
                )
            };
            let mut buttons = h_flex().flex_wrap().gap_2().child(
                Button::new(("edit-link", index))
                    .small()
                    .label("Edit relationship")
                    .on_click(cx.listener({
                        let snapshot = bible.clone();
                        move |this, _, w, cx| {
                            let link = &snapshot.links[index];
                            let snapshot = snapshot.clone();
                            this.form(
                                "Edit relationship · changes return to review",
                                vec![
                                    ("From ID", link.from.clone()),
                                    ("Relationship", link.label.clone()),
                                    ("To ID", link.to.clone()),
                                ],
                                move |this, v, w, cx| {
                                    this.save_bible(
                                        snapshot.clone(),
                                        BibleChange::Link {
                                            index,
                                            from: v[0].clone(),
                                            label: v[1].clone(),
                                            to: v[2].clone(),
                                        },
                                        w,
                                        cx,
                                    )
                                },
                                w,
                                cx,
                            );
                        }
                    })),
            );
            let actions = if link.state == Standing::Proposed {
                &[
                    ("Approve", Standing::Approved),
                    ("Reject", Standing::Rejected),
                ][..]
            } else {
                &[("Return to review", Standing::Proposed)][..]
            };
            for &(title, state) in actions {
                let snapshot = bible.clone();
                buttons = buttons.child(Button::new((title, index)).small().label(title).on_click(
                    cx.listener(move |this, _, w, cx| {
                        this.save_bible(
                            snapshot.clone(),
                            BibleChange::Review { index, state },
                            w,
                            cx,
                        )
                    }),
                ));
            }
            view = view.child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("{direction} · {}", link.state.label())),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(endpoint("from", &link.from, cx))
                            .child(format!("→ {} →", link.label))
                            .child(endpoint("to", &link.to, cx)),
                    )
                    .child(div().text_sm().child(evidence(&link.sources)))
                    .child(buttons),
            );
        }
        if *page != BiblePage::Review {
            for (id, fact) in &bible.facts {
                if matches!(page,BiblePage::Profile(key) if id.as_ref()!=Some(key)) {
                    continue;
                }
                view = view.child(div().text_sm().child(fact.clone()));
            }
        }
        view
    }
}
