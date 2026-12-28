//! Novel navigation, project operations and editorial review. All manuscript
//! I/O shares the editor's blocking pool and conflict-aware file buffers.
use super::*;
use gpui_kit::component::input::{Input, InputState};
use qt_novel::{Book, MODES, Progress, Scene, Suggestion, words};
use std::rc::Rc;

mod actions;
mod editorial;
pub(super) mod project_tree;

pub(super) enum BookReport {
    Text(String),
    Feedback(Vec<qt_novel::FeedbackReview>, usize),
    Cards,
    Graph(Box<actions::graph::Board>),
    Reader(Box<actions::reader::Preview>),
    Bible(std::sync::Arc<qt_novel::Bible>, BiblePage),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum BiblePage {
    Directory,
    Profile(String),
    Review,
}

#[derive(Default)]
pub(super) struct Novel {
    pub(super) book: Option<Book>,
    pub(super) writing: bool,
    resume_project: bool,
    folded_chapters: HashSet<String>,
    progress: Option<Progress>,
    index: qt_novel::ManuscriptIndex,
    pub(super) files: bool,
    pub(super) focus: bool,
    restore_sidebar: bool,
    wide: bool,
    pub(super) typewriter: bool,
    busy: bool,
    pub(super) report: Option<BookReport>,
    review: Option<Revision>,
    review_generation: u64,
    generation: u64,
    graph_scroll: ScrollHandle,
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

impl Document {
    // The toolbar and scene list render together, including during token streaming.
    fn words(&self, cx: &App) -> usize {
        if let Some((revision, count)) = self.word_count.get()
            && revision == self.revision
        {
            return count;
        }
        let count = words(&self.input.read(cx).value());
        self.word_count.set(Some((self.revision, count)));
        count
    }
}

fn word_label(count: usize) -> String {
    if count == 1 {
        "1 word".into()
    } else {
        format!("{count} words")
    }
}

fn prose_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["md", "markdown", "txt"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        })
}

impl Workspace {
    pub(super) fn is_prose(&self, path: &Path) -> bool {
        (self.editor.novel.writing
            || self.editor.novel.book.is_some()
            || self.editor.novel.resume_project && self.engine.workspace_profile().is_some())
            && prose_path(path)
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
                let progress = Progress::load(&root, &book);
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
                        if book.project && this.editor.novel.book.is_none() {
                            this.editor.novel.files = true;
                        }
                        this.editor.novel.book = Some(book);
                        this.editor.novel.progress = match progress {
                            Ok(data) => Some(data),
                            Err(err) => {
                                editor_error("Check scene files in Explorer", &err, window, cx);
                                None
                            }
                        };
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
            return doc.words(cx);
        }
        self.editor
            .novel
            .progress
            .as_ref()
            .and_then(|p| p.counts.get(path))
            .copied()
            .unwrap_or_default()
    }

    fn toggle_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_running_threads() || self.editor.novel.busy {
            return;
        }
        let writing = self.engine.workspace_profile().is_none();
        if writing {
            if self.editor.novel.resume_project {
                qt_runtime::novel::activate(&self.engine);
                self.reload_book(false, window, cx);
            } else {
                qt_runtime::novel::activate_writing(&self.engine);
            }
        } else {
            self.editor.novel.resume_project = self.editor.novel.book.take().is_some();
            self.editor.novel.generation += 1;
            self.editor.novel.report = None;
            self.editor.novel.typewriter = false;
            self.engine.clear_workspace_profile();
            self.editor.novel.review_generation += 1;
            self.editor.novel.review = None;
            if self.editor.novel.focus {
                self.toggle_focus(window, cx);
            }
        }
        self.editor.novel.writing = writing && !self.editor.novel.resume_project;
        self.composer.update(cx, |input, cx| {
            input.set_placeholder(
                if writing {
                    "Ask for feedback or explore an idea…  (@ to attach files)"
                } else {
                    super::super::CODE_PLACEHOLDER
                },
                window,
                cx,
            )
        });
        for doc in &self.editor.tabs {
            let prose = writing && prose_path(&doc.path);
            doc.input.update(cx, |state, cx| {
                state.set_soft_wrap(prose, window, cx);
                state.set_line_number(!prose, window, cx);
                state.set_cursor_surrounding_lines(None, window, cx);
                state.set_scroll_beyond_last_line(None, window, cx);
            });
        }
        if self.editor.view == View::Thread {
            self.set_project_view(View::Editor, window, cx);
        }
        cx.notify();
    }

    pub(super) fn novel_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let writing = self.engine.workspace_profile().is_some();
        let running = self.has_running_threads();
        let locked = self.editor.novel.busy
            || running
            || (writing
                && !self.editor.novel.writing
                && self
                    .editor
                    .novel
                    .book
                    .as_ref()
                    .is_none_or(|book| !book.project));
        h_flex()
            .gap_1()
            .flex_wrap()
            .children(
                [
                    (false, "Develop", Glyph::Code),
                    (true, "Write", Glyph::Feather),
                ]
                .into_iter()
                .map(|(mode, title, icon)| {
                    Button::new(title)
                        .small()
                        .icon(icon)
                        .label(title)
                        .when(mode != writing, |btn| btn.ghost())
                        .when(mode == writing, |btn| btn.primary())
                        .disabled(mode != writing && locked)
                        .tooltip(if running {
                            "Wait for running threads before switching modes"
                        } else if mode {
                            "Write and organize Markdown in this project"
                        } else {
                            "Use the project's development tools"
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if mode != writing {
                                this.toggle_writing(w, cx);
                            } else if this.editor.view == View::Thread {
                                this.set_project_view(View::Editor, w, cx);
                            }
                        }))
                }),
            )
            .when(writing, |bar| {
                bar.child(
                    Button::new("novel-workspace")
                        .small()
                        .ghost()
                        .icon(Glyph::BookOpen)
                        .label("Novel menu")
                        .disabled(self.editor.novel.busy)
                        .on_click(cx.listener(|this, _, w, cx| {
                            if this.editor.novel.book.is_some() {
                                this.novel_menu(w, cx);
                            } else if this.editor.novel.writing {
                                this.project_menu(w, cx);
                            } else {
                                this.reload_book(true, w, cx);
                            }
                        })),
                )
            })
    }

    pub(super) fn draft_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("create-draft")
            .small()
            .ghost()
            .icon(Glyph::FilePlus)
            .when(self.editor.view != View::Split, |btn| {
                btn.label("New draft")
            })
            .tooltip("Create a Markdown file in the project folder")
            .disabled(self.editor.novel.busy)
            .on_click(cx.listener(|this, _, window, cx| {
                this.editor.novel.busy = true;
                this.editor_job(
                    |root| Ok(EditorFiles::open(root)?.create_draft()?),
                    |this, result, window, cx| {
                        this.editor.novel.busy = false;
                        match result {
                            Ok(path) => {
                                this.load_directory(PathBuf::new(), window, cx);
                                this.open_file(path, window, cx);
                            }
                            Err(err) => editor_error("Could not create draft", &err, window, cx),
                        }
                        cx.notify();
                    },
                    window,
                    cx,
                );
                cx.notify();
            }))
    }

    fn import_twine_dialog(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.new_book_dialog(true, w, cx)
    }

    fn new_book_dialog(&self, import: bool, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self
            .cwd()
            .parent()
            .unwrap_or(self.cwd())
            .join(if import {
                "Imported story"
            } else {
                "Untitled book"
            })
            .display()
            .to_string();
        let mut fields = vec![
            (
                if import { "Twine file" } else { "Book title" },
                String::new(),
            ),
            ("Project folder", folder),
        ];
        if !import {
            fields.push(("Twine file (optional)", String::new()));
        }
        let heading = if import {
            "Import Twine HTML or Twee into an empty folder"
        } else {
            "Create a book or import Twine"
        };
        self.form(
            heading,
            fields,
            move |this, values, window, cx| {
                let path = PathBuf::from(values[1].trim());
                let title = values[0].trim().to_owned();
                let file = if import {
                    title.as_str()
                } else {
                    values[2].trim()
                };
                let source = (!file.is_empty()).then(|| PathBuf::from(file));
                if !path.is_absolute()
                    || source.as_ref().is_some_and(|s| !s.is_absolute())
                    || (source.is_none() && title.is_empty())
                {
                    let message = if import {
                        "Enter absolute paths for the Twine file and destination folder."
                    } else {
                        "Enter a title or an absolute Twine file path, and an absolute folder path."
                    };
                    window.push_notification(Notification::warning(message), cx);
                    return;
                }
                this.create_book_project(path, title, source, window, cx);
            },
            window,
            cx,
        );
    }

    fn create_book_project(
        &mut self,
        path: PathBuf,
        title: String,
        source: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.novel.busy = true;
        self.editor_job(
            move |_| {
                let (title, warnings) = if let Some(source) = source {
                    let (book, warnings) = qt_novel::import_twine(&source, &path)?;
                    (book.title, warnings)
                } else {
                    std::fs::create_dir_all(&path)?;
                    anyhow::ensure!(
                        std::fs::read_dir(&path)?.next().is_none(),
                        "Choose a new or empty folder"
                    );
                    let path = path.canonicalize()?;
                    Book::create(&path, &title)?;
                    (title, Vec::new())
                };
                Ok((path.canonicalize()?, title, warnings))
            },
            |this, result, window, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok((path, title, warnings)) => {
                        if !warnings.is_empty() {
                            let message = format!(
                                "Imported with {} warnings. See research/import-report.md.",
                                warnings.len()
                            );
                            window.push_notification(Notification::warning(message), cx);
                        }
                        if path == this.cwd() {
                            this.editor.novel.writing = false;
                            qt_runtime::novel::activate(&this.engine);
                            let engine = this.engine.clone();
                            this.engine
                                .runtime_handle()
                                .spawn_blocking(move || engine.reload_resources());
                            this.reload_book(true, window, cx);
                        } else {
                            cx.emit(crate::workspace::WorkspaceEvent::OpenNovel(path, title))
                        }
                    }
                    Err(err) => editor_error("Could not create novel", &err, window, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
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
            .when(selected, |card| card.bg(theme.primary.opacity(0.16)))
            .hover(|card| card.bg(theme.secondary))
            .child(
                div()
                    .text_sm()
                    .child(format!("{}  {}", index + 1, scene.title)),
            )
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                if scene.status.is_empty() {
                    word_label(count)
                } else {
                    format!("{} · {}", scene.status, word_label(count))
                },
            ))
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
                this.move_scene(&drag.0, &id, window, cx);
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
            .bg(cx.theme().secondary.opacity(0.32))
            .gap_1()
            .child(
                div()
                    .p_2()
                    .text_sm()
                    .truncate()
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
                            .icon(Glyph::Plus)
                            .label("Scene")
                            .on_click(cx.listener(|this, _, w, cx| this.new_scene(w, cx))),
                    )
                    .child(
                        Button::new("show-files")
                            .small()
                            .ghost()
                            .icon(Glyph::Folder)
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
                    .border_t_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                Button::new("bible")
                    .small()
                    .ghost()
                    .icon(Glyph::NotebookText)
                    .label("Story notes")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.open_file("story/notes.json".into(), w, cx)
                    })),
            )
            .child(
                Button::new("style")
                    .small()
                    .ghost()
                    .icon(Glyph::PenLine)
                    .label("Voice & style")
                    .on_click(
                        cx.listener(|this, _, w, cx| this.open_file("style.md".into(), w, cx)),
                    ),
            )
    }

    pub(super) fn render_book_report(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let report = self.editor.novel.report.as_ref();
        let cards = matches!(report, Some(BookReport::Cards));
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
                    .flex_wrap()
                    .when(matches!(report, Some(BookReport::Feedback(..))), |el| {
                        el.child(self.feedback_toolbar(cx))
                    })
                    .when(cards, |el| {
                        el.child(
                            Button::new("graph-view")
                                .small()
                                .label("Story graph")
                                .on_click(cx.listener(|this, _, w, cx| this.open_graph(w, cx))),
                        )
                        .child("Drag scenes to reorder")
                    })
                    .when(matches!(report, Some(BookReport::Graph(_))), |el| {
                        el.child(self.graph_toolbar(cx))
                    }),
            )
            .child(div().id("book-report").min_h_0().flex_1().map(|el| {
                if let Some(BookReport::Graph(board)) = report {
                    return el
                        .overflow_scroll()
                        .track_scroll(&self.editor.novel.graph_scroll)
                        .child(self.graph_canvas(board, cx));
                }
                if let Some(BookReport::Reader(preview)) = report {
                    return el.p_3().child(self.render_reader(preview, cx));
                }
                let el = el.overflow_y_scroll().p_3();
                if cards && let Some(book) = &self.editor.novel.book {
                    el.child(
                        h_flex().flex_wrap().gap_2().items_start().children(
                            book.scenes
                                .iter()
                                .enumerate()
                                .map(|(i, s)| self.scene_card(s, i, true, cx).into_any_element()),
                        ),
                    )
                } else if let Some(BookReport::Bible(data, page)) = report {
                    el.child(self.render_bible(data, page, cx))
                } else if let Some(BookReport::Feedback(items, index)) = report {
                    el.child(items[*index].report())
                } else if let Some(BookReport::Text(text)) = report {
                    el.child(text.clone())
                } else {
                    el
                }
            }))
    }
}

fn scene_index(book: &Book, id: &str) -> anyhow::Result<usize> {
    book.scenes
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| anyhow::anyhow!("Scene no longer exists"))
}
