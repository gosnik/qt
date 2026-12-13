//! Novel navigation, project operations and editorial review. All manuscript
//! I/O shares the editor's blocking pool and conflict-aware file buffers.
use super::*;
use gpui_kit::component::input::{Input, InputState};
use qt_novel::{Book, MODES, Progress, Scene, Suggestion, words};
use std::rc::Rc;

mod actions;
mod editorial;

#[derive(Default)]
pub(super) struct Novel {
    pub(super) book: Option<Book>,
    progress: Option<Progress>,
    index: qt_novel::ManuscriptIndex,
    pub(super) files: bool,
    pub(super) focus: bool,
    restore_sidebar: bool,
    wide: bool,
    pub(super) typewriter: bool,
    busy: bool,
    pub(super) report: Option<String>,
    cards: bool,
    review: Option<Revision>,
    generation: u64,
}

impl Novel {
    pub(super) fn width(&self) -> f32 {
        if self.wide { 1040. } else { 740. }
    }
}

struct Revision {
    input: Entity<EditorState>,
    expected: String,
    changes: Vec<Suggestion>,
}

#[derive(Clone)]
struct Card(String, String);
impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .bg(cx.theme().background)
            .p_2()
            .child(self.1.clone())
    }
}

impl Workspace {
    pub(super) fn is_prose(&self, path: &Path) -> bool {
        self.editor.novel.book.is_some() && path.extension().is_some_and(|ext| ext == "md")
    }

    pub(in crate::workspace) fn reload_book(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.novel.generation += 1;
        let generation = self.editor.novel.generation;
        self.editor_job(
            |root| {
                if Book::pending_restore(&root)?.is_some() {
                    return Ok(None);
                }
                let book = Book::load(&root)?;
                let progress = Progress::load(&root, &book)?;
                Ok(Some((book, progress)))
            },
            move |this, result, window, cx| {
                if generation != this.editor.novel.generation {
                    return;
                }
                match result {
                    Ok(None) => this.confirm_recovery(window, cx),
                    Ok(Some((book, progress))) => {
                        let first = book.scenes.first().map(Scene::path);
                        this.editor.novel.book = Some(book);
                        this.editor.novel.progress = Some(progress);
                        if open {
                            this.composer.update(cx, |input,cx|input.set_placeholder(
                                "Ask about a scene, explore an idea or request feedback…  (/ for writing prompts, @ for files)",window,cx));
                            this.set_project_view(View::Editor, window, cx);
                            if let Some(path) = first {
                                this.open_file(path, window, cx);
                            }
                        }
                    }
                    Err(err) => editor_error("Could not load novel", &err, window, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn current_scene(&self) -> Option<&Scene> {
        let path = &self.editor.current()?.path;
        self.editor
            .novel
            .book
            .as_ref()?
            .scenes
            .iter()
            .find(|scene| scene.path() == *path)
    }

    fn scene_words(&self, path: &Path, cx: &App) -> usize {
        if let Some(doc) = self.editor.tabs.iter().find(|d| d.path == path && d.dirty) {
            return words(&doc.input.read(cx).value());
        }
        self.editor
            .novel
            .progress
            .as_ref()
            .and_then(|p| p.counts.get(path))
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn novel_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.engine.workspace_profile().is_some();
        Button::new("novel-workspace")
            .small()
            .ghost()
            .label(if active { "Novel menu" } else { "New novel" })
            .disabled(self.editor.novel.busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.editor.novel.book.is_some() {
                    this.novel_menu(window, cx);
                } else if active {
                    this.reload_book(true, window, cx);
                } else {
                    let folder = this
                        .cwd()
                        .parent()
                        .unwrap_or(this.cwd())
                        .join("New novel")
                        .display()
                        .to_string();
                    this.form(
                        "Create novel in an empty folder",
                        vec![("Book title", String::new()), ("Project folder", folder)],
                        move |this, values, window, cx| {
                            let title = values[0].trim().to_string();
                            let path = PathBuf::from(values[1].trim());
                            if !path.is_absolute() || title.is_empty() {
                                window.push_notification(
                                    Notification::warning(
                                        "Enter a title and an absolute folder path.",
                                    ),
                                    cx,
                                );
                                return;
                            }
                            this.editor.novel.busy = true;
                            this.editor_job(
                                move |_| {
                                    std::fs::create_dir_all(&path)?;
                                    anyhow::ensure!(
                                        std::fs::read_dir(&path)?.next().is_none(),
                                        "Choose a new or empty folder"
                                    );
                                    let path = path.canonicalize()?;
                                    Book::create(&path, &title)?;
                                    Ok((path, title))
                                },
                                |this, result, window, cx| {
                                    this.editor.novel.busy = false;
                                    match result {
                                        Ok((path, _)) if path == this.cwd() => {
                                            qt_runtime::novel::activate(&this.engine);
                                            let engine = this.engine.clone();
                                            this.engine
                                                .runtime_handle()
                                                .spawn_blocking(move || engine.reload_resources());
                                            this.reload_book(true, window, cx);
                                        }
                                        Ok((path, title)) => {
                                            cx.emit(crate::workspace::WorkspaceEvent::OpenNovel(
                                                path, title,
                                            ))
                                        }
                                        Err(err) => {
                                            editor_error("Could not create novel", &err, window, cx)
                                        }
                                    }
                                    cx.notify();
                                },
                                window,
                                cx,
                            );
                        },
                        window,
                        cx,
                    );
                }
            }))
    }

    fn form(
        &self,
        title: &'static str,
        values: Vec<(&'static str, String)>,
        done: impl Fn(&mut Self, Vec<String>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let fields = values
            .into_iter()
            .map(|(label, value)| {
                (
                    label,
                    cx.new(|cx| InputState::new(window, cx).default_value(value)),
                )
            })
            .collect::<Vec<_>>();
        let done = Rc::new(done);
        let first = fields.first().map(|(_, f)| f.clone());
        window.open_dialog(cx, move |dialog, _, _| {
            let fields = fields.clone();
            let run = done.clone();
            let weak = weak.clone();
            dialog
                .title(title)
                .w(px(540.))
                .child(
                    v_flex()
                        .gap_2()
                        .children(fields.iter().map(|(label, input)| {
                            h_flex()
                                .gap_2()
                                .child(div().w(px(124.)).text_sm().child(*label))
                                .child(div().flex_1().child(Input::new(input)))
                        })),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("novel-form-cancel")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("novel-form-ok")
                                .primary()
                                .label("Continue")
                                .on_click(move |_, window, cx| {
                                    let values = fields
                                        .iter()
                                        .map(|(_, input)| input.read(cx).value().to_string())
                                        .collect();
                                    window.close_dialog(cx);
                                    let _ =
                                        weak.update(cx, |this, cx| run(this, values, window, cx));
                                }),
                        ),
                )
        });
        if let Some(first) = first {
            window.defer(cx, move |window, cx| {
                first.update(cx, |s, cx| s.focus(window, cx))
            });
        }
    }

    fn pick(
        &self,
        title: &'static str,
        items: Vec<PickerItem>,
        done: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        open_picker(
            title,
            "Filter…",
            items,
            None,
            move |item, window, cx| {
                let _ = weak.update(cx, |this, cx| done(this, item.value, window, cx));
            },
            window,
            cx,
        );
    }

    fn scene_card(
        &self,
        scene: &Scene,
        index: usize,
        cards: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let path = scene.path();
        let selected = self.editor.selected.as_ref() == Some(&path);
        let count = self.scene_words(&path, cx);
        let id = scene.id.clone();
        let theme = cx.theme().clone();
        v_flex()
            .id(("scene", index))
            .flex_none()
            .p_2()
            .gap_1()
            .cursor_pointer()
            .rounded_md()
            .when(cards, |card| {
                card.w(px(232.))
                    .min_h(px(140.))
                    .border_1()
                    .border_color(theme.border)
            })
            .when(selected, |card| card.bg(theme.secondary))
            .hover(|card| card.bg(theme.secondary))
            .child(
                div()
                    .text_sm()
                    .child(format!("{}  {}", index + 1, scene.title)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} · {count} words", scene.status)),
            )
            .when(cards, |card| {
                card.child(div().text_xs().child(format!(
                    "{} · {} · Day {}",
                    scene.chapter, scene.pov, scene.day
                )))
                .child(div().text_sm().child(scene.summary.clone()))
            })
            .on_drag(Card(id.clone(), scene.title.clone()), |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .on_drop(cx.listener(move |this, drag: &Card, window, cx| {
                let source = drag.0.clone();
                let dest = id.clone();
                if source == dest {
                    return;
                }
                this.modify_book(
                    move |book, _| {
                        let from = scene_index(book, &source)?;
                        let to = scene_index(book, &dest)?;
                        let scene = book.scenes.remove(from);
                        book.scenes.insert(to, scene);
                        Ok(())
                    },
                    window,
                    cx,
                );
            }))
            .on_click(
                cx.listener(move |this, _, window, cx| this.open_file(path.clone(), window, cx)),
            )
    }

    pub(super) fn render_manuscript(
        &self,
        book: &Book,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let total: usize = book
            .scenes
            .iter()
            .map(|s| self.scene_words(&s.path(), cx))
            .sum();
        let baseline = self.editor.novel.progress.as_ref().and_then(|p| p.baseline);
        let mut rows = vec![];
        let mut previous = "";
        for (index, scene) in book.scenes.iter().enumerate() {
            if previous != scene.chapter {
                previous = &scene.chapter;
                rows.push(
                    div()
                        .px_2()
                        .pt_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(scene.chapter.clone())
                        .into_any_element(),
                );
            }
            rows.push(self.scene_card(scene, index, false, cx).into_any_element());
        }
        v_flex()
            .size_full()
            .min_h_0()
            .p_1()
            .gap_1()
            .child(
                div()
                    .p_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(book.title.clone()),
            )
            .child(
                div()
                    .px_2()
                    .text_xs()
                    .child(format!("{total} / {} words", book.target)),
            )
            .children(baseline.map(|base| {
                div().px_2().text_xs().child(format!(
                    "Today {:+} / {}",
                    total as i64 - base as i64,
                    book.daily_target
                ))
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .child(
                        Button::new("add-scene")
                            .small()
                            .ghost()
                            .label("+ Scene")
                            .on_click(cx.listener(|this, _, w, cx| this.new_scene(w, cx))),
                    )
                    .child(
                        Button::new("show-files")
                            .small()
                            .ghost()
                            .label("Files")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.novel.files = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("scene-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                Button::new("bible")
                    .small()
                    .ghost()
                    .label("Story notes")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.open_file("story/notes.json".into(), w, cx)
                    })),
            )
            .child(
                Button::new("style")
                    .small()
                    .ghost()
                    .label("Voice & style")
                    .on_click(
                        cx.listener(|this, _, w, cx| this.open_file("style.md".into(), w, cx)),
                    ),
            )
    }

    pub(super) fn render_book_report(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = self.editor.novel.cards;
        v_flex()
            .size_full()
            .min_h_0()
            .p_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("close-report")
                            .label("Back to draft")
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.novel.report = None;
                                cx.notify();
                            })),
                    )
                    .when(cards, |el| el.child("Drag scenes to reorder")),
            )
            .child(
                div()
                    .id("book-report")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .map(|el| {
                        if cards && let Some(book) = &self.editor.novel.book {
                            el.child(h_flex().flex_wrap().gap_2().items_start().children(
                                book.scenes.iter().enumerate().map(|(i, s)| {
                                    self.scene_card(s, i, true, cx).into_any_element()
                                }),
                            ))
                        } else {
                            el.child(self.editor.novel.report.clone().unwrap_or_default())
                        }
                    }),
            )
    }
}

fn scene_index(book: &Book, id: &str) -> anyhow::Result<usize> {
    book.scenes
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| anyhow::anyhow!("Scene no longer exists"))
}
