//! The IDE view belongs to the project workspace. File buffers are independent
//! of the selected conversation; review and context always use that conversation.

mod navigation;
mod novel;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, Position};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::editor_files::{EditorDirEntry, EditorFileError, EditorFiles};

use super::dock::Pane;
use super::picker::{PickerItem, open_picker};
use super::{OpenProjectFiles, SaveProjectFile, Workspace};
use crate::transcript::TranscriptDiff;

const CONTEXT_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    Thread,
    Editor,
    Split,
}

#[derive(Default)]
pub(super) struct ProjectEditor {
    pub view: View,
    novel: novel::Novel,
    tree_scroll: ScrollHandle,
    directories: HashMap<PathBuf, Vec<EditorDirEntry>>,
    expanded: HashSet<PathBuf>,
    loading: HashSet<PathBuf>,
    opening_files: HashSet<PathBuf>,
    tabs: Vec<Document>,
    selected: Option<PathBuf>,
    pending_location: Option<(PathBuf, Position)>,
    navigation: navigation::Navigation,
    review: Option<Review>,
    thread_diffs: Vec<TranscriptDiff>,
    git_loading: bool,
    watch: Option<Task<()>>,
}

struct Document {
    path: PathBuf,
    input: Entity<EditorState>,
    /// Exact bytes from the last successful load/save, including line endings.
    disk: String,
    /// The equivalent editor text with LF line endings.
    baseline: String,
    dirty: bool,
    revision: u64,
    word_count: std::cell::Cell<Option<(u64, usize)>>,
    saving: bool,
    conflict: Option<String>,
    _changes: Subscription,
}

#[derive(Clone)]
pub(super) struct EditorContext {
    pub label: String,
    pub text: String,
}

#[derive(Clone)]
enum Review {
    Thread(Option<usize>),
    WorkingTree(String),
}

impl Workspace {
    pub(crate) fn open_project_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.engine.is_ssh_project() {
            window.push_notification(
                Notification::info("The project editor is unavailable for SSH projects."),
                cx,
            );
            return;
        }
        self.set_project_view(View::Editor, window, cx);
    }

    pub(super) fn focus_project_view(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.view == View::Editor {
            if let Some(doc) = self
                .editor
                .current()
                .filter(|_| self.editor.review.is_none())
            {
                doc.input.update(cx, |input, cx| input.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        } else {
            if self.editor.view == View::Split {
                self.project_dock.show(Pane::Agent, window, cx);
            }
            self.composer
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn set_project_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.view = view;
        if view == View::Editor && !self.editor.novel.focus {
            self.project_dock.show_editor(window, cx);
        }
        if view != View::Thread && !self.editor.directories.contains_key(Path::new("")) {
            self.load_directory(PathBuf::new(), window, cx);
        }
        self.watch_editor_files(window, cx);
        self.focus_project_view(window, cx);
        cx.notify();
    }

    /// Keep the disk read on the blocking pool; the callback only applies UI state.
    fn editor_job<T: Send + 'static>(
        &self,
        work: impl FnOnce(PathBuf) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.cwd().to_path_buf();
        let run = self
            .engine
            .runtime_handle()
            .spawn_blocking(move || work(root));
        cx.spawn_in(window, async move |this, cx| {
            let result = run
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |this, window, cx| done(this, result, window, cx));
        })
        .detach();
    }

    fn load_directory(&mut self, relative: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.loading.insert(relative.clone()) {
            return;
        }
        let dir = relative.clone();
        self.editor_job(
            move |root| Ok(EditorFiles::open(&root)?.list_dir(&dir)?),
            move |this, result, window, cx| {
                this.editor.loading.remove(&relative);
                match result {
                    Ok(entries) => {
                        this.editor.directories.insert(relative, entries);
                    }
                    Err(err) => editor_error("Could not list files", &err, window, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.novel.report = None;
        self.editor.selected = Some(path.clone());
        self.editor.review = None;
        if self.editor.view == View::Thread {
            self.set_project_view(View::Split, window, cx);
        }
        if self.editor.view == View::Split {
            self.project_dock.show(Pane::Editor, window, cx);
        } else if !self.editor.novel.focus {
            self.project_dock.show_editor(window, cx);
        }
        if let Some(doc) = self.editor.current() {
            let input = doc.input.clone();
            self.focus_open_file(&path, &input, window, cx);
            cx.notify();
            return;
        }
        if !self.editor.opening_files.insert(path.clone()) {
            cx.notify();
            return;
        }
        let relative = path.clone();
        self.editor_job(
            move |root| Ok(EditorFiles::open(&root)?.load(&relative)?.contents),
            move |this, result, window, cx| {
                this.editor.opening_files.remove(&path);
                match result {
                    Ok(text) => {
                        let baseline = normalized(&text);
                        let prose = this.is_prose(&path);
                        let padding = (prose && this.editor.novel.typewriter).then_some(14);
                        let input = cx.new(|cx| {
                            EditorState::new(window, cx)
                                .line_number(!prose)
                                .soft_wrap(prose)
                                .cursor_surrounding_lines(padding)
                                .scroll_beyond_last_line(padding)
                                .language(editor_language(&path))
                                .default_value(baseline.clone())
                        });
                        let key = path.clone();
                        let changes =
                            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                                if matches!(event, InputEvent::Change)
                                    && let Some(doc) =
                                        this.editor.tabs.iter_mut().find(|doc| doc.path == key)
                                {
                                    doc.dirty = input.read(cx).value().as_ref() != doc.baseline;
                                    doc.revision = doc.revision.wrapping_add(1);
                                    cx.notify();
                                }
                            });
                        if this.shown
                            && this.editor.view != View::Thread
                            && this.editor.selected.as_ref() == Some(&path)
                            && this.editor.review.is_none()
                        {
                            this.focus_open_file(&path, &input, window, cx);
                        }
                        this.editor.tabs.push(Document {
                            path,
                            input,
                            disk: text,
                            baseline,
                            dirty: false,
                            revision: 0,
                            word_count: Default::default(),
                            saving: false,
                            conflict: None,
                            _changes: changes,
                        });
                    }
                    Err(err) => {
                        if this.editor.selected.as_ref() == Some(&path) {
                            this.editor.selected = None;
                        }
                        if this
                            .editor
                            .pending_location
                            .as_ref()
                            .is_some_and(|(pending, _)| pending == &path)
                        {
                            this.editor.pending_location = None;
                        }
                        editor_error("Could not open file", &err, window, cx);
                    }
                }
                cx.notify();
            },
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn open_editor_location(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remember_link_origin(cx);
        self.open_editor_position(
            path,
            line.map(|line| Position::new(line.saturating_sub(1), 0)),
            window,
            cx,
        );
    }

    fn open_editor_position(
        &mut self,
        path: PathBuf,
        position: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = if path.is_absolute() {
            let Ok(relative) = path.strip_prefix(self.cwd()) else {
                window.push_notification(Notification::warning("File is outside the project."), cx);
                return;
            };
            relative.to_path_buf()
        } else {
            path
        };
        self.editor.pending_location = position.map(|position| (path.clone(), position));
        self.open_file(path, window, cx);
    }

    fn focus_open_file(
        &mut self,
        path: &Path,
        input: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let location = self
            .editor
            .pending_location
            .take()
            .and_then(|(pending, position)| (pending == path).then_some(position));
        input.update(cx, |input, cx| {
            if let Some(position) = location {
                input.set_cursor_position(position, window, cx);
            } else {
                input.focus(window, cx);
            }
        });
    }

    pub(super) fn quick_open_files(
        &mut self,
        _: &OpenProjectFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine.is_ssh_project() {
            window.push_notification(
                Notification::info("Local file search is unavailable for SSH projects."),
                cx,
            );
            return;
        }
        let weak = cx.entity().downgrade();
        self.editor_job(
            |root| Ok(EditorFiles::open(&root)?.find_files()?),
            move |this, result, window, cx| {
                if !this.shown {
                    return;
                }
                match result {
                    Ok(paths) => {
                        let items = paths
                            .iter()
                            .enumerate()
                            .map(|(index, path)| {
                                PickerItem::new(index.to_string(), file_name(path))
                                    .detail(path.display().to_string())
                            })
                            .collect();
                        let picker = open_picker(
                            "Open project file",
                            "Search by name or path",
                            items,
                            None,
                            move |item, window, cx| {
                                if let Some(path) = item
                                    .value
                                    .parse::<usize>()
                                    .ok()
                                    .and_then(|index| paths.get(index))
                                {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.open_file(path.clone(), window, cx)
                                    });
                                }
                            },
                            window,
                            cx,
                        );
                        picker.update(cx, |picker, cx| picker.limit_results(150, cx));
                    }
                    Err(err) => editor_error("Could not find project files", &err, window, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn save_project_file(
        &mut self,
        _: &SaveProjectFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.view == View::Thread || self.editor.review.is_some() {
            return;
        }
        let Some(doc) = self
            .editor
            .current_mut()
            .filter(|doc| doc.dirty && !doc.saving)
        else {
            return;
        };
        let path = doc.path.clone();
        let relative = path.clone();
        let baseline = doc.input.read(cx).value().to_string();
        let disk = restore_line_endings(&baseline, &doc.disk);
        let saved = disk.clone();
        let expected = doc.disk.clone();
        doc.saving = true;
        let novel = !self.editor.novel.writing && self.engine.workspace_profile().is_some();
        self.editor_job(
            move |root| {
                let save =
                    |root: &Path| Ok(EditorFiles::open(root)?.save(&relative, &expected, &disk)?);
                if novel {
                    qt_novel::with_book_lock(&root, save)
                } else {
                    save(&root)
                }
            },
            move |this, result, window, cx| {
                if let Some(doc) = this.editor.tabs.iter_mut().find(|doc| doc.path == path) {
                    doc.saving = false;
                    match result {
                        Ok(()) => {
                            doc.disk = saved;
                            doc.baseline = baseline;
                            doc.dirty = doc.input.read(cx).value().as_ref() != doc.baseline;
                            doc.conflict = None;
                            if this.editor.novel.book.is_some() {
                                this.reload_book(false, window, cx);
                            }
                        }
                        Err(err) => {
                            if err.downcast_ref::<EditorFileError>().is_some_and(|error| {
                                matches!(error, EditorFileError::ExternalChange(_))
                            }) {
                                doc.conflict =
                                    Some("Changed on disk. Your edits are preserved.".into());
                            }
                            editor_error("Could not save file", &err, window, cx);
                        }
                    }
                }
                cx.notify();
            },
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn watch_editor_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shown || self.editor.view == View::Thread {
            self.editor.watch = None;
            return;
        }
        if self.editor.watch.is_some() {
            return;
        }
        let root = self.cwd().to_path_buf();
        let runtime = self.engine.runtime_handle();
        self.editor.watch = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let paths = match this.update(cx, |this, _| {
                    this.editor
                        .tabs
                        .iter()
                        .filter(|doc| !doc.saving)
                        .map(|doc| (doc.path.clone(), doc.input.entity_id(), doc.disk.clone()))
                        .collect::<Vec<_>>()
                }) {
                    Ok(paths) => paths,
                    Err(_) => break,
                };
                if !paths.is_empty() {
                    let root = root.clone();
                    let result = runtime
                        .spawn_blocking(move || {
                            let files = EditorFiles::open(&root);
                            paths
                                .into_iter()
                                .map(|(path, id, disk)| {
                                    let text = files
                                        .as_ref()
                                        .map_err(ToString::to_string)
                                        .and_then(|files| {
                                            files
                                                .load(&path)
                                                .map(|file| file.contents)
                                                .map_err(|err| err.to_string())
                                        });
                                    (path, id, disk, text)
                                })
                                .collect::<Vec<_>>()
                        })
                        .await;
                    if let Ok(results) = result
                        && this
                            .update_in(cx, |this, window, cx| {
                                let mut changed = false;
                                for (path, id, previous, result) in results {
                                    if let Some(doc) = this.editor.tabs.iter_mut().find(|doc| {
                                        doc.path == path
                                            && doc.input.entity_id() == id
                                            && !doc.saving
                                            && doc.disk == previous
                                    }) {
                                        changed |= doc.apply_disk_result(result, window, cx);
                                    }
                                }
                                if changed {
                                    if this.editor.novel.book.is_some() {
                                        this.reload_book(false, window, cx);
                                    }
                                    cx.notify();
                                }
                            })
                            .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        }));
    }

    fn close_editor_tab(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.editor.tabs.iter().position(|doc| doc.path == path) else {
            return;
        };
        let doc = &self.editor.tabs[index];
        if doc.saving {
            return;
        }
        if doc.dirty {
            let weak = cx.entity().downgrade();
            let path = path.to_path_buf();
            window.open_alert_dialog(cx, move |alert, _, _| {
                let weak = weak.clone();
                let path = path.clone();
                alert
                    .confirm()
                    .title("Discard unsaved edits?")
                    .description(format!("Close {} and discard your edits.", path.display()))
                    .ok_text("Discard edits")
                    .cancel_text("Cancel")
                    .on_ok(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.editor.remove_tab(&path);
                            cx.notify();
                        });
                        true
                    })
            });
        } else {
            self.editor.remove_tab(path);
            cx.notify();
        }
    }

    fn add_editor_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.editor.current() else {
            return;
        };
        let input = doc.input.read(cx);
        let selection = input.selected_value();
        let text = if selection.is_empty() {
            input.value()
        } else {
            selection.clone()
        };
        let scope = match (selection.is_empty(), doc.dirty) {
            (true, false) => "file",
            (true, true) => "unsaved file",
            (false, false) => "selection",
            (false, true) => "unsaved selection",
        };
        let label = format!("{} ({scope})", doc.path.display());
        self.attach_editor_context(label, &text, window, cx);
    }

    fn attach_editor_context(
        &mut self,
        label: String,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if content.len() > CONTEXT_LIMIT {
            window.push_notification(
                Notification::warning(
                    "An editor attachment can be at most 64 KiB. Select a smaller excerpt.",
                ),
                cx,
            );
            return;
        }
        let text = format!("Editor context from {label}:\n{content}");
        self.editor_context.retain(|item| item.label != label);
        self.editor_context.push(EditorContext { label, text });
        self.set_project_view(View::Split, window, cx);
    }

    fn reload_editor_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.editor.current().filter(|doc| !doc.saving) else {
            return;
        };
        let path = doc.path.clone();
        if !doc.dirty {
            self.read_editor_file_again(path, window, cx);
            return;
        }
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            let path = path.clone();
            alert
                .confirm()
                .title("Reload file from disk?")
                .description("Reloading replaces your unsaved edits with the disk contents.")
                .ok_text("Reload from disk")
                .cancel_text("Cancel")
                .on_ok(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.read_editor_file_again(path.clone(), window, cx);
                    });
                    true
                })
        });
    }

    fn read_editor_file_again(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self
            .editor
            .tabs
            .iter()
            .find(|doc| doc.path == path && !doc.saving)
        else {
            return;
        };
        let id = doc.input.entity_id();
        let text = doc.input.read(cx).text().clone();
        let original = doc.disk.clone();
        let relative = path.clone();
        self.editor_job(
            move |root| Ok(EditorFiles::open(&root)?.load(relative)?.contents),
            move |this, result, window, cx| {
                match result {
                    Ok(contents) => {
                        if let Some(doc) = this.editor.tabs.iter_mut().find(|doc| {
                            doc.path == path
                                && doc.input.entity_id() == id
                                && !doc.saving
                                && doc.disk == original
                                && doc.input.read(cx).text() == &text
                        }) {
                            doc.replace_from_disk(contents, window, cx);
                        }
                    }
                    Err(err) => editor_error("Could not reload file", &err, window, cx),
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn review_thread_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.review = Some(Review::Thread(None));
        self.set_project_view(View::Split, window, cx);
        self.project_dock.show(Pane::Editor, window, cx);
    }

    fn review_working_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.review = Some(Review::WorkingTree(String::new()));
        if self.editor.git_loading {
            cx.notify();
            return;
        }
        self.editor.git_loading = true;
        self.editor_job(
            |root| qt_core::editor_git::working_tree_changes(&root),
            |this, result, _, cx| {
                this.editor.git_loading = false;
                if let Some(Review::WorkingTree(text)) = &mut this.editor.review {
                    *text = match result {
                        Ok(patch) if patch.trim().is_empty() => "Working tree is clean.".into(),
                        Ok(patch) => patch,
                        Err(err) => format!("{err:#}"),
                    };
                }
                cx.notify();
            },
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_project_views(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.engine.is_ssh_project() {
            return h_flex();
        }
        let current = self.editor.view;
        h_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .child(
                        Icon::new(Glyph::FolderOpen)
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(div().truncate().text_sm().child(file_name(self.cwd()))),
            )
            .flex_wrap()
            .children(
                [
                    (View::Thread, "Thread", Glyph::MessageSquare),
                    (View::Editor, "Editor", Glyph::FileCode),
                    (View::Split, "Split", Glyph::Columns2),
                ]
                .into_iter()
                .map(|(view, label, icon)| {
                    Button::new(SharedString::from(format!("project-view-{label}")))
                        .icon(icon)
                        .label(label)
                        .small()
                        .when(current != view, |button| button.ghost())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_project_view(view, window, cx)
                        }))
                }),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border).mx_1())
            .child(self.novel_switch(cx))
    }

    pub(super) fn render_project_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.editor.novel.focus {
            return self.render_code_editor(cx).into_any_element();
        }
        self.project_dock.editor_area.clone().into_any_element()
    }

    pub(super) fn render_project_files(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(book) = &self.editor.novel.book
            && !self.editor.novel.files
        {
            return self.render_manuscript(book, cx).into_any_element();
        }
        v_flex()
            .size_full()
            .min_h_0()
            .bg(cx.theme().secondary.opacity(0.32))
            .child(
                h_flex()
                    .flex_none()
                    .px_1()
                    .py_1()
                    .gap_1()
                    .when(self.editor.novel.book.is_some(), |el| {
                        el.child(
                            Button::new("to-manuscript")
                                .ghost()
                                .small()
                                .icon(Glyph::BookOpen)
                                .label("Manuscript")
                                .tooltip("Open manuscript navigator and word targets")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.editor.novel.files = false;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("editor-refresh-files")
                            .icon(IconName::RefreshCw)
                            .ghost()
                            .small()
                            .tooltip("Refresh files")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let expanded =
                                    this.editor.expanded.iter().cloned().collect::<Vec<_>>();
                                this.load_directory(PathBuf::new(), window, cx);
                                for path in expanded {
                                    this.load_directory(path, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("quick-open-files")
                            .icon(IconName::Search)
                            .ghost()
                            .small()
                            .tooltip("Quick open (Ctrl/Cmd+P)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.quick_open_files(&OpenProjectFiles, window, cx)
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("editor-file-tree")
                    .track_scroll(&self.editor.tree_scroll)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_hidden()
                    .overflow_y_scroll()
                    .vertical_scrollbar(&self.editor.tree_scroll)
                    .pb_2()
                    .children(self.manuscript_tree(cx))
                    .children(self.render_file_tree(Path::new(""), 0, cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_code_editor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let doc = self.editor.current();
        let viewing_file = self.editor.review.is_none();
        let prose = doc.is_some_and(|doc| self.is_prose(&doc.path));
        let novel = self.editor.novel.book.is_some() || self.editor.novel.writing;
        if self.editor.novel.report.is_some() {
            return self.render_book_report(cx).into_any_element();
        }
        v_flex()
            .key_context(super::EDITOR_CONTEXT)
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(
                h_flex()
                    .id("editor-tab-strip")
                    .overflow_x_scroll()
                    .flex_none()
                    .bg(theme.secondary.opacity(0.38))
                    .border_b_1()
                    .border_color(theme.border)
                    .children(self.editor.tabs.iter().map(|tab| {
                        let path = tab.path.clone();
                        let close_path = path.clone();
                        let id = tab.input.entity_id();
                        let selected = viewing_file && self.editor.selected.as_ref() == Some(&path);
                        let title = self
                            .editor
                            .novel
                            .book
                            .as_ref()
                            .and_then(|book| book.scenes.iter().find(|scene| scene.path() == path))
                            .map(|scene| scene.title.clone())
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| file_name(&path));
                        let name = format!("{title}{}", if tab.dirty { " •" } else { "" });
                        h_flex()
                            .flex_none()
                            .px_1()
                            .py_1()
                            .border_t_2()
                            .border_color(if selected {
                                theme.primary
                            } else {
                                theme.primary.opacity(0.)
                            })
                            .when(selected, |tab| tab.bg(theme.background))
                            .child(
                                Button::new(("editor-tab", id))
                                    .label(name)
                                    .small()
                                    .ghost()
                                    .tooltip(path.display().to_string())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_file(path.clone(), window, cx)
                                    })),
                            )
                            .child(
                                Button::new(("editor-tab-close", id))
                                    .icon(IconName::Close)
                                    .xsmall()
                                    .ghost()
                                    .tooltip("Close file")
                                    .disabled(tab.saving)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.close_editor_tab(&close_path, window, cx)
                                    })),
                            )
                    })),
            )
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(theme.border)
                    .when(!novel, |el| el.child(self.render_editor_navigation(cx)))
                    .when(
                        self.editor.novel.writing
                            || self.editor.novel.book.as_ref().is_some_and(|b| b.project),
                        |el| el.child(self.draft_button(cx)),
                    )
                    .when(novel, |el| el.child(self.render_workshop(cx)))
                    .child(
                        Button::new("editor-save")
                            .icon(Glyph::Save)
                            .tooltip("Save (Ctrl/Cmd+S)")
                            .small()
                            .ghost()
                            .disabled(
                                !viewing_file || doc.is_none_or(|doc| !doc.dirty || doc.saving),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_project_file(&SaveProjectFile, window, cx)
                            })),
                    )
                    .child(
                        Button::new("editor-context")
                            .icon(Glyph::MessageSquarePlus)
                            .tooltip("Add selection or file to thread")
                            .small()
                            .ghost()
                            .disabled(!viewing_file || doc.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_editor_context(window, cx)
                            })),
                    )
                    .when(!novel, |el| {
                        el.child(
                            Button::new("editor-review-thread")
                                .label("Thread changes")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.review_thread_changes(window, cx)
                                })),
                        )
                        .child(
                            Button::new("editor-review-git")
                                .label("Working tree")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.review_working_tree(window, cx)
                                })),
                        )
                    }),
            )
            .when(novel, |el| el.child(self.render_word_review(cx)))
            .child(div().flex_1().min_h_0().min_w_0().map(|el| {
                if let Some(review) = self.editor.review.as_ref() {
                    el.child(self.render_editor_review(review, cx))
                } else if let Some(doc) = doc {
                    el.child(
                        v_flex()
                            .size_full()
                            .min_h_0()
                            .children(doc.conflict.as_ref().map(|message| {
                                h_flex()
                                    .px_2()
                                    .py_1()
                                    .gap_2()
                                    .flex_wrap()
                                    .text_sm()
                                    .child(div().text_color(theme.warning).child(message.clone()))
                                    .child(
                                        Button::new("editor-reload")
                                            .label("Reload from disk")
                                            .small()
                                            .ghost()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reload_editor_file(window, cx)
                                            })),
                                    )
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .when(prose, |el| {
                                        el.max_w(px(self.editor.novel.width()))
                                            .mx_auto()
                                            .px_4()
                                            .py_2()
                                    })
                                    .child(
                                        Editor::new(&doc.input)
                                            .when(prose, |el| {
                                                el.font_family(theme.font_family.clone())
                                                    .text_size(px(18.))
                                                    .line_height(relative(1.6))
                                            })
                                            .h(relative(1.))
                                            .bordered(false)
                                            .aria_label(doc.path.display().to_string()),
                                    ),
                            ),
                    )
                } else if self.editor.novel.writing && self.editor.selected.is_none() {
                    el.child(
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Writing"))
                            .child(div().text_sm().text_color(theme.muted_foreground).child(
                                "Open a draft or use + beside a Markdown file to add a scene.",
                            ))
                            .child(
                                Button::new("find-draft")
                                    .ghost()
                                    .small()
                                    .icon(Glyph::Search)
                                    .label("Open file…")
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.quick_open_files(&OpenProjectFiles, w, cx)
                                    })),
                            ),
                    )
                } else {
                    el.child(
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(if self.editor.selected.is_some() {
                                "Opening file…"
                            } else {
                                "Choose a project file to open."
                            }),
                    )
                }
            }))
            .into_any_element()
    }

    fn render_file_tree(
        &self,
        dir: &Path,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(entries) = self.editor.directories.get(dir) else {
            return vec![
                div()
                    .px_2()
                    .text_xs()
                    .child(if self.editor.loading.contains(dir) {
                        "Loading…"
                    } else {
                        "Files unavailable"
                    })
                    .into_any_element(),
            ];
        };
        let theme = cx.theme().clone();
        let mut rows = Vec::new();
        for entry in entries {
            let path = entry.path.clone();
            let expanded = self.editor.expanded.contains(&path);
            let is_dir = entry.is_dir;
            let selected =
                self.editor.selected.as_ref() == Some(&path) && self.editor.review.is_none();
            let name = file_name(&path);
            let action_path = path.clone();
            rows.push(
                h_flex()
                    .flex_none()
                    .id(SharedString::from(format!(
                        "editor-file-{}",
                        path.display()
                    )))
                    .pl(px(8. + depth.min(8) as f32 * 14.))
                    .pr_1()
                    .h(px(25.))
                    .gap_1p5()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|el| el.bg(theme.muted))
                    .when(selected, |el| el.bg(theme.primary.opacity(0.16)))
                    .child(
                        Icon::new(if is_dir {
                            if expanded {
                                Glyph::FolderOpen
                            } else {
                                Glyph::Folder
                            }
                        } else if self.is_prose(&path) {
                            Glyph::FileText
                        } else {
                            Glyph::File
                        })
                        .small()
                        .text_color(if selected {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        }),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(name))
                    .when(
                        !is_dir
                            && self.editor.novel.book.is_some()
                            && novel::project_tree::markdown(&path),
                        |row| {
                            row.on_drag(
                                novel::project_tree::MarkdownFile(path.clone()),
                                |file, _, _, cx| cx.new(|_| file.clone()),
                            )
                        },
                    )
                    .when(!is_dir, |row| {
                        row.children(self.file_scene_action(&path, cx))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_dir {
                            if !this.editor.expanded.remove(&action_path) {
                                this.editor.expanded.insert(action_path.clone());
                                this.load_directory(action_path.clone(), window, cx);
                            }
                            cx.notify();
                        } else {
                            this.open_file(action_path.clone(), window, cx);
                        }
                    }))
                    .into_any_element(),
            );
            if is_dir && expanded {
                rows.extend(self.render_file_tree(&path, depth + 1, cx));
            }
        }
        rows
    }

    fn render_editor_review(&self, review: &Review, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let thread_diffs = match review {
            Review::Thread(_) => self.editor.thread_diffs.as_slice(),
            Review::WorkingTree(_) => &[],
        };
        let selected_diff = match review {
            Review::Thread(index) => index
                .and_then(|i| thread_diffs.get(i))
                .or_else(|| thread_diffs.first()),
            Review::WorkingTree(_) => None,
        };
        let (title, detail, text) = match review {
            Review::Thread(_) => (
                "Thread changes",
                "Recorded tool edits · Shell and external changes may be absent",
                selected_diff
                    .map(|item| item.diff.clone())
                    .unwrap_or_else(|| "No recorded diffs in this thread.".into()),
            ),
            Review::WorkingTree(text) => (
                "Working tree",
                "Git changes across the project",
                if self.editor.git_loading {
                    "Loading Git changes…".into()
                } else {
                    text.clone()
                },
            ),
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                v_flex().px_3().py_2().gap_1().child(title).child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                ),
            )
            .children(selected_diff.map(|diff| {
                let path = diff.path.clone();
                let line = first_diff_line(&diff.diff);
                let patch = diff.diff.clone();
                let label = format!(
                    "Thread diff · {}",
                    diff.title
                        .as_deref()
                        .or(diff.path.as_deref())
                        .unwrap_or("recorded edit")
                );
                h_flex()
                    .px_2()
                    .gap_1()
                    .flex_wrap()
                    .children(path.map(|path| {
                        Button::new("open-reviewed-file")
                            .label("Open file")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_editor_location(PathBuf::from(&path), line, window, cx);
                            }))
                    }))
                    .child(
                        Button::new("attach-thread-diff")
                            .label("Add diff to thread")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.attach_editor_context(label.clone(), &patch, window, cx);
                            })),
                    )
            }))
            .children((thread_diffs.len() > 1).then(|| {
                h_flex()
                    .id("thread-diff-list")
                    .overflow_x_scroll()
                    .px_2()
                    .gap_1()
                    .children(thread_diffs.iter().enumerate().map(|(i, diff)| {
                        Button::new(("thread-diff", i))
                            .label(
                                diff.title
                                    .as_ref()
                                    .or(diff.path.as_ref())
                                    .cloned()
                                    .unwrap_or_else(|| format!("Edit {}", i + 1)),
                            )
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.editor.review = Some(Review::Thread(Some(i)));
                                cx.notify();
                            }))
                    }))
            }))
            .child(
                div()
                    .id("editor-diff")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .p_3()
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .whitespace_nowrap()
                    .child(text),
            )
    }

    pub(super) fn has_thread_diffs(&self) -> bool {
        !self.editor.thread_diffs.is_empty()
    }

    pub(super) fn refresh_thread_diffs(&mut self, cx: &mut Context<Self>) {
        self.editor.thread_diffs = self
            .transcript
            .read(cx)
            .recorded_tool_diffs_for_branch(&self.conversation.branch());
        cx.notify();
    }

    pub(super) fn reset_thread_review(&mut self) {
        self.editor.navigation.clear_thread_reviews();
        if let Some(Review::Thread(index)) = &mut self.editor.review {
            *index = None;
        }
    }
}

impl ProjectEditor {
    pub(super) fn busy_or_dirty(&self) -> bool {
        self.tabs.iter().any(|doc| doc.saving || doc.dirty)
    }

    pub(super) fn is_saving(&self) -> bool {
        self.tabs.iter().any(|doc| doc.saving)
    }

    fn current(&self) -> Option<&Document> {
        let path = self.selected.as_ref()?;
        self.tabs.iter().find(|doc| &doc.path == path)
    }

    fn current_mut(&mut self) -> Option<&mut Document> {
        let path = self.selected.as_ref()?;
        self.tabs.iter_mut().find(|doc| &doc.path == path)
    }

    fn remove_tab(&mut self, path: &Path) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|doc| doc.path == path && !doc.saving)
        {
            self.tabs.remove(index);
            if self.selected.as_deref() == Some(path) {
                self.selected = self
                    .tabs
                    .get(index)
                    .or_else(|| self.tabs.last())
                    .map(|doc| doc.path.clone());
            }
        }
    }
}

impl Document {
    fn replace_from_disk(&mut self, text: String, window: &mut Window, cx: &mut App) {
        self.revision = self.revision.wrapping_add(1);
        self.baseline = normalized(&text);
        self.disk = text;
        self.dirty = false;
        self.conflict = None;
        self.input.update(cx, |state, cx| {
            state.set_value(self.baseline.clone(), window, cx)
        });
    }

    fn apply_disk_result(
        &mut self,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let warning = match result {
            Ok(text) if text == self.disk => None,
            Ok(text) if !self.dirty => {
                self.replace_from_disk(text, window, cx);
                return true;
            }
            Ok(_) => Some("Changed on disk. Your edits are preserved.".to_string()),
            Err(err) => Some(err),
        };
        if self.conflict != warning {
            self.conflict = warning;
            return true;
        }
        false
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn editor_language(path: &Path) -> &'static str {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("Dockerfile" | "Containerfile") => return "Dockerfile",
        Some("Makefile" | "GNUmakefile") => return "Makefile",
        _ => {}
    }
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
    {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "py" => "python",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" => "markdown",
        "sh" | "bash" | "zsh" => "bash",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" | "hh" | "hxx" | "ipp" => "cpp",
        _ => "",
    }
}

fn first_diff_line(diff: &str) -> Option<u32> {
    let hunk = diff.lines().find(|line| line.starts_with("@@ "))?;
    let (_, new_range) = hunk.split_once(" +")?;
    let line = new_range.split([',', ' ']).next()?;
    line.parse().ok()
}

fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn restore_line_endings(text: &str, original: &str) -> String {
    let mut endings = original
        .match_indices('\n')
        .map(|(offset, _)| offset > 0 && original.as_bytes()[offset - 1] == b'\r');
    let default_crlf = endings.clone().next().unwrap_or(false);
    let mut result = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(body) = line.strip_suffix('\n') {
            result.push_str(body);
            if endings.next().unwrap_or(default_crlf) {
                result.push('\r');
            }
            result.push('\n');
        } else {
            result.push_str(line);
        }
    }
    result
}

fn editor_error(message: &str, err: &anyhow::Error, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(format!("{message}: {err:#}")), cx);
}
