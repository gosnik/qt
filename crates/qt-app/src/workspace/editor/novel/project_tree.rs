//! The manuscript is an ordered projection of the project tree. Tree actions
//! only change manifest metadata; the editor keeps its original path and buffer.
use super::*;

#[derive(Clone)]
pub(in crate::workspace::editor) struct MarkdownFile(pub(in crate::workspace::editor) PathBuf);

impl Render for MarkdownFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .p_2()
            .child(file_name(&self.0))
    }
}

#[derive(Clone)]
struct Chapter(String);

impl Render for Chapter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .p_2()
            .child(if self.0.is_empty() {
                "Unassigned".to_owned()
            } else {
                self.0.clone()
            })
    }
}

impl Workspace {
    pub(super) fn project_menu(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick(
            "Novel tools",
            vec![
                PickerItem::new("link", "Add current Markdown file as a scene"),
                PickerItem::new("here", "Enable novel tools in this project")
                    .detail("Create novel.json and missing story notes and style guide here"),
                PickerItem::new("twine", "Import from Twine"),
                PickerItem::new("separate", "Create a separate book…"),
            ],
            |this, action, w, cx| match action.as_str() {
                "link" => this.organize_current(w, cx),
                "here" => this.start_manuscript(None, w, cx),
                "twine" => this.import_twine_dialog(w, cx),
                _ => this.new_book_dialog(false, w, cx),
            },
            w,
            cx,
        );
    }

    fn start_manuscript(
        &mut self,
        first: Option<(PathBuf, String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.novel.busy || self.has_running_threads() {
            w.push_notification(
                Notification::warning("Wait for pending operations and running threads first."),
                cx,
            );
            return;
        }
        let menu = first.is_none();
        self.editor.novel.busy = true;
        self.editor_job(
            move |root| {
                qt_novel::with_book_lock(&root, |root| {
                    let book = Book::start_project(root, first)?;
                    let progress = Progress::load(root, &book)?;
                    Ok((book, progress))
                })
            },
            move |this, result, w, cx| {
                this.editor.novel.busy = false;
                match result {
                    Ok((book, progress)) => {
                        qt_runtime::novel::activate(&this.engine);
                        this.editor.novel.writing = false;
                        this.editor.novel.files = true;
                        let first = book.scenes.first().map(Scene::path);
                        this.editor.novel.book = Some(book);
                        if let Some(path) = first {
                            this.open_file(path, w, cx);
                        }
                        this.editor.novel.progress = Some(progress);
                        this.load_directory(PathBuf::new(), w, cx);
                        if menu {
                            this.novel_menu(w, cx);
                        }
                    }
                    Err(err) => editor_error("Could not organize manuscript", &err, w, cx),
                }
                cx.notify();
            },
            w,
            cx,
        );
        cx.notify();
    }

    pub(super) fn organize_current(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.editor.current().filter(|doc| markdown(&doc.path)) {
            self.organize_file(doc.path.clone(), w, cx);
        } else {
            w.push_notification(
                Notification::info("Choose + beside a Markdown file in Explorer."),
                cx,
            );
        }
    }

    fn organize_file(&self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let scene = self
            .editor
            .novel
            .book
            .as_ref()
            .and_then(|book| book.scenes.iter().find(|s| s.path() == path));
        let chapter = scene.map(|s| s.chapter.clone()).unwrap_or_default();
        let title = scene.map(|s| s.title.clone()).unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        let id = scene.map(|s| s.id.clone());
        self.form(
            if id.is_some() {
                "Organize scene"
            } else if self.editor.novel.book.is_none() {
                "Add scene · create novel.json in this project"
            } else {
                "Add file to manuscript"
            },
            {
                let mut fields = vec![("Chapter", chapter), ("Scene title", title)];
                if scene.is_some_and(|scene| scene.file.is_some()) {
                    fields.push(("Source file", path.to_string_lossy().into_owned()));
                }
                fields
            },
            move |this, values, w, cx| {
                let title = values[1].trim().to_owned();
                let chapter = values[0].trim().to_owned();
                let path = path.clone();
                let id = id.clone();
                this.editor.novel.folded_chapters.remove(&chapter);
                if this.editor.novel.book.is_none() {
                    this.start_manuscript(Some((path, title, chapter)), w, cx);
                } else {
                    this.modify_book(
                        move |book, root| {
                            if let Some(id) = id {
                                anyhow::ensure!(!title.is_empty(), "Enter a scene title");
                                book.assign_chapter(&id, &chapter)?;
                                let index = scene_index(book, &id)?;
                                book.scenes[index].title = title;
                                if let Some(source) = values.get(2) {
                                    book.scenes[index].file = Some(PathBuf::from(source));
                                    book.scenes[index].read(root)?;
                                }
                                Ok(())
                            } else {
                                book.link_scene(root, path, &title, &chapter)
                            }
                        },
                        w,
                        cx,
                    );
                }
            },
            w,
            cx,
        );
    }

    pub(in crate::workspace::editor) fn file_scene_action(
        &self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        if !markdown(path) || !(self.editor.novel.writing || self.editor.novel.book.is_some()) {
            return None;
        }
        let linked = self
            .editor
            .novel
            .book
            .as_ref()
            .is_some_and(|book| book.scenes.iter().any(|s| s.path() == path));
        let path = path.to_owned();
        Some(
            Button::new(SharedString::from(format!("organize-{}", path.display())))
                .xsmall()
                .ghost()
                .icon(if linked { Glyph::BookOpen } else { Glyph::Plus })
                .tooltip(if linked {
                    "Edit chapter and scene title"
                } else {
                    "Add as a scene in this project"
                })
                .disabled(self.editor.novel.busy)
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.organize_file(path.clone(), w, cx);
                })),
        )
    }

    pub(in crate::workspace::editor) fn manuscript_tree(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let Some(book) = self.editor.novel.book.as_ref() else {
            return rows;
        };
        let theme = cx.theme().clone();
        let mut last = None;
        for (i, scene) in book.scenes.iter().enumerate() {
            if last != Some(&scene.chapter) {
                last = Some(&scene.chapter);
                let chapter = scene.chapter.clone();
                let rename = chapter.clone();
                let target = chapter.clone();
                let file_target = chapter.clone();
                let chapter_target = chapter.clone();
                let folded = self.editor.novel.folded_chapters.contains(&chapter);
                rows.push(
                    h_flex()
                        .id(("chapter", i))
                        .h(px(28.))
                        .flex_none()
                        .px_1()
                        .gap_1()
                        .cursor_pointer()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|row| row.bg(theme.muted))
                        .child(
                            Icon::new(if folded {
                                Glyph::ChevronRight
                            } else {
                                Glyph::ChevronDown
                            })
                            .small(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(if chapter.is_empty() {
                                    "Unassigned".to_string()
                                } else {
                                    chapter.clone()
                                }),
                        )
                        .child(
                            Button::new(("rename-chapter", i))
                                .xsmall()
                                .ghost()
                                .icon(Glyph::PenLine)
                                .tooltip("Rename chapter")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.rename_chapter(rename.clone(), w, cx);
                                })),
                        )
                        .on_drag(Chapter(chapter.clone()), |drag, _, _, cx| {
                            cx.new(|_| drag.clone())
                        })
                        .drag_over::<Chapter>(|row, _, _, cx| {
                            row.bg(cx.theme().primary.opacity(0.18))
                        })
                        .on_drop(cx.listener(move |this, source: &Chapter, w, cx| {
                            if source.0 != chapter_target {
                                let from = source.0.clone();
                                let to = chapter_target.clone();
                                this.modify_book(
                                    move |book, _| book.move_chapter(&from, &to),
                                    w,
                                    cx,
                                );
                            }
                        }))
                        .drag_over::<MarkdownFile>(|row, _, _, cx| {
                            row.bg(cx.theme().primary.opacity(0.18))
                        })
                        .on_drop(cx.listener(move |this, source: &MarkdownFile, w, cx| {
                            let path = source.0.clone();
                            let chapter = file_target.clone();
                            this.modify_book(
                                move |book, root| {
                                    if let Some(scene) =
                                        book.scenes.iter().find(|s| s.path() == path)
                                    {
                                        return book.assign_chapter(&scene.id.clone(), &chapter);
                                    }
                                    let title = path
                                        .file_stem()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned();
                                    book.link_scene(root, path, &title, &chapter)
                                },
                                w,
                                cx,
                            );
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.editor.novel.folded_chapters.remove(&chapter) {
                                this.editor.novel.folded_chapters.insert(chapter.clone());
                            }
                            cx.notify();
                        }))
                        .drag_over::<Card>(|row, _, _, cx| row.bg(cx.theme().primary.opacity(0.18)))
                        .on_drop(cx.listener(move |this, card: &Card, w, cx| {
                            let id = card.0.clone();
                            let chapter = target.clone();
                            this.modify_book(
                                move |book, _| book.assign_chapter(&id, &chapter),
                                w,
                                cx,
                            );
                        }))
                        .into_any_element(),
                );
            }
            if self.editor.novel.folded_chapters.contains(&scene.chapter) {
                continue;
            }
            let path = scene.path();
            let edit = path.clone();
            let target = scene.id.clone();
            let selected = self.editor.selected.as_ref() == Some(&path);
            rows.push(
                h_flex()
                    .id(("project-scene", i))
                    .h(px(27.))
                    .flex_none()
                    .pl_5()
                    .pr_1()
                    .gap_1()
                    .cursor_pointer()
                    .rounded_sm()
                    .text_sm()
                    .hover(|row| row.bg(theme.muted))
                    .when(selected, |row| row.bg(theme.primary.opacity(0.18)))
                    .child(Icon::new(Glyph::FileText).small().text_color(theme.primary))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(scene.title.clone()),
                    )
                    .child(
                        Button::new(("edit-scene", i))
                            .ghost()
                            .xsmall()
                            .icon(Glyph::PenLine)
                            .tooltip(format!("Edit chapter and title · {}", path.display()))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.organize_file(edit.clone(), w, cx);
                            })),
                    )
                    .on_drag(
                        Card(scene.id.clone(), scene.title.clone()),
                        |drag, _, _, cx| cx.new(|_| drag.clone()),
                    )
                    .drag_over::<Card>(|row, _, _, cx| row.bg(cx.theme().primary.opacity(0.24)))
                    .on_drop(cx.listener(move |this, drag: &Card, w, cx| {
                        this.move_scene(&drag.0, &target, w, cx)
                    }))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.open_file(path.clone(), w, cx)),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .pt_2()
                .mt_1()
                .px_2()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("PROJECT FILES")
                .into_any_element(),
        );
        rows
    }

    pub(super) fn move_scene(
        &mut self,
        source: &str,
        target: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if source == target {
            return;
        }
        let source = source.to_string();
        let target = target.to_string();
        self.modify_book(
            move |book, _| {
                let from = scene_index(book, &source)?;
                let to = scene_index(book, &target)?;
                let chapter = book.scenes[to].chapter.clone();
                let mut scene = book.scenes.remove(from);
                scene.chapter = chapter;
                book.scenes.insert(to, scene);
                Ok(())
            },
            w,
            cx,
        );
    }

    fn rename_chapter(&self, old: String, w: &mut Window, cx: &mut Context<Self>) {
        self.form(
            "Rename chapter",
            vec![("Chapter", old.clone())],
            move |this, v, w, cx| {
                let old = old.clone();
                let name = v[0].trim().to_owned();
                this.modify_book(
                    move |book, _| {
                        anyhow::ensure!(
                            name == old || !book.scenes.iter().any(|s| s.chapter == name),
                            "Chapter already exists. Drag scenes to it instead."
                        );
                        for scene in &mut book.scenes {
                            if scene.chapter == old {
                                scene.chapter.clone_from(&name);
                            }
                        }
                        Ok(())
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        )
    }
}

pub(in crate::workspace::editor) fn markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}
