//! Project settings (the ChatGPT desktop app's project dialog): the folder
//! (when creating a project), a display name, instructions added to the
//! system prompt of every thread in the folder, and files whose contents are
//! added as project context. Saved in `projects.json` by the shell.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::projects::{PROJECT_FILE_MAX_BYTES, Project, project_name};

/// What the dialog saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectValues {
    pub folder: PathBuf,
    /// Blank for the folder name.
    pub name: String,
    pub instructions: String,
    pub files: Vec<PathBuf>,
}

/// Called with the values when the user saves; an error keeps the dialog
/// open and is shown in it.
pub type SaveHandler = Rc<dyn Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String>>;

pub struct ProjectSettings {
    /// The project folder when editing; the folder a typed relative path is
    /// resolved against when creating.
    base: PathBuf,
    creating: bool,
    folder_input: Entity<InputState>,
    name_input: Entity<InputState>,
    instructions: Entity<TextareaState>,
    path_input: Entity<InputState>,
    files: Vec<PathBuf>,
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// How a project file entry is stored: relative to the project folder when
/// inside it, else absolute.
pub fn stored_path(project: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(project)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// One line about a file entry: size, truncation or the problem.
pub fn file_status(path: &Path) -> (bool, String) {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let size = meta.len() as usize;
            let mut text = qt_core::util::human_bytes(size);
            if size > PROJECT_FILE_MAX_BYTES {
                text.push_str(&format!(
                    " (first {} used)",
                    qt_core::util::human_bytes(PROJECT_FILE_MAX_BYTES)
                ));
            }
            (true, text)
        }
        Ok(_) => (false, "not a file".into()),
        Err(_) => (false, "not found".into()),
    }
}

/// The folder typed in the new-project dialog, checked.
pub fn chosen_folder(base: &Path, typed: &str) -> Result<PathBuf, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Choose the project folder.".into());
    }
    let path = qt_core::util::resolve_path(base, typed);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => Ok(path.canonicalize().unwrap_or(path)),
        Ok(_) => Err(format!("{} is not a folder.", path.display())),
        Err(_) => Err(format!("{} not found.", path.display())),
    }
}

impl ProjectSettings {
    fn new(
        base: PathBuf,
        project: Option<&Project>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let creating = project.is_none();
        let folder_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Folder path, for example ~/code/app")
        });
        let name_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Defaults to the folder name");
            if let Some(project) = project
                && project.name != project_name(&project.path)
            {
                state.set_value(project.name.clone(), window, cx);
            }
            state
        });
        let instructions = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(6, 16)
                .placeholder("How the assistant should work in this project: conventions, tone, things to avoid…");
            if let Some(project) = project {
                state.set_value(project.instructions.clone(), window, cx);
            }
            state
        });
        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Path (relative to the project folder or absolute)")
        });
        // File statuses depend on the folder.
        let subscriptions = vec![
            cx.subscribe(&folder_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.message = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            base,
            creating,
            folder_input,
            name_input,
            instructions,
            path_input,
            files: project.map(|p| p.files.clone()).unwrap_or_default(),
            message: None,
            _subscriptions: subscriptions,
        }
    }

    /// Edit the settings of `project` in a dialog.
    pub fn edit(
        project: Project,
        on_save: impl Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("{} — project settings", project.name);
        let view = cx.new(|cx| Self::new(project.path.clone(), Some(&project), window, cx));
        let field = view.read(cx).instructions.clone();
        Self::open(view, title, "Save", Rc::new(on_save), window, cx);
        // The dialog takes focus when it opens; give it to the textarea after.
        window.defer(cx, move |window, cx| {
            field.update(cx, |s, cx| s.focus(window, cx))
        });
    }

    /// Create a project: choose its folder, then the same settings.
    /// Relative folder paths are resolved against `base`.
    pub fn create(
        base: PathBuf,
        on_save: impl Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = cx.new(|cx| Self::new(base, None, window, cx));
        let field = view.read(cx).folder_input.clone();
        Self::open(
            view,
            "New project".into(),
            "Create",
            Rc::new(on_save),
            window,
            cx,
        );
        window.defer(cx, move |window, cx| {
            field.update(cx, |s, cx| s.focus(window, cx))
        });
    }

    fn open(
        view: Entity<Self>,
        title: String,
        ok: &'static str,
        on_save: SaveHandler,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.open_dialog(cx, move |dialog, _, _| {
            let (save_view, save) = (view.clone(), on_save.clone());
            let (enter_view, enter_save) = (view.clone(), on_save.clone());
            dialog
                .title(title.clone())
                .w(px(640.))
                // Enter in the path field adds the file and keeps the dialog
                // open; elsewhere it saves.
                .on_ok(move |_, window, cx| {
                    let typed = !enter_view
                        .read(cx)
                        .path_input
                        .read(cx)
                        .value()
                        .trim()
                        .is_empty();
                    if typed {
                        enter_view.update(cx, |v, cx| v.add_typed(window, cx));
                        return false;
                    }
                    Self::save(&enter_view, &enter_save, window, cx)
                })
                .child(view.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("project-cancel")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("project-save").label(ok).primary().on_click(
                            move |_, window, cx| {
                                if Self::save(&save_view, &save, window, cx) {
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
    }

    /// Hand the values to `on_save`; false (and the problem shown) when
    /// they are not valid or saving failed.
    fn save(view: &Entity<Self>, on_save: &SaveHandler, window: &mut Window, cx: &mut App) -> bool {
        let result = view
            .read(cx)
            .values(cx)
            .and_then(|values| on_save(values, window, cx));
        match result {
            Ok(()) => true,
            Err(message) => {
                view.update(cx, |v, cx| {
                    v.message = Some(message);
                    cx.notify();
                });
                false
            }
        }
    }

    /// The project folder: fixed when editing, typed when creating.
    fn folder(&self, cx: &App) -> Result<PathBuf, String> {
        if self.creating {
            chosen_folder(&self.base, &self.folder_input.read(cx).value())
        } else {
            Ok(self.base.clone())
        }
    }

    /// The folder file entries are relative to (best effort while the
    /// folder of a new project is not chosen yet).
    fn file_base(&self, cx: &App) -> PathBuf {
        self.folder(cx).unwrap_or_else(|_| self.base.clone())
    }

    /// The values to save.
    fn values(&self, cx: &App) -> Result<ProjectValues, String> {
        Ok(ProjectValues {
            folder: self.folder(cx)?,
            name: self.name_input.read(cx).value().trim().to_string(),
            instructions: self.instructions.read(cx).value().to_string(),
            files: self.files.clone(),
        })
    }

    fn add(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let stored = stored_path(&self.file_base(cx), &path);
        if stored.as_os_str().is_empty() {
            return;
        }
        if !self.files.contains(&stored) {
            self.files.push(stored);
        }
        self.message = None;
        cx.notify();
    }

    fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.path_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let path = qt_core::util::resolve_path(&self.file_base(cx), &text);
        self.add(path, cx);
        self.path_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn browse_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add project files".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picked.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.add(path, cx);
                    }
                }
                Ok(Err(err)) => {
                    this.message = Some(format!(
                        "File picker unavailable: {err:#}. Type the path instead."
                    ));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    fn browse_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Project folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(dir) = paths.into_iter().next() {
                        let text = dir.display().to_string();
                        this.folder_input
                            .update(cx, |s, cx| s.set_value(text, window, cx));
                        this.message = None;
                        cx.notify();
                    }
                }
                Ok(Err(err)) => {
                    this.message = Some(format!(
                        "Folder picker unavailable: {err:#}. Type the path instead."
                    ));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }
}

impl Render for ProjectSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let base = self.file_base(cx);
        let label = |text: &'static str| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let mut files = v_flex().gap_1();
        if self.files.is_empty() {
            files = files.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("No files. Their contents are added to every thread's context."),
            );
        }
        for (i, file) in self.files.iter().enumerate() {
            let (ok, status) = file_status(&project_file(&base, file));
            files = files.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(file.display().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if ok { muted } else { theme.danger })
                            .child(status),
                    )
                    .child(
                        Button::new(("remove-file", i))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i < this.files.len() {
                                    this.files.remove(i);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        let folder = if self.creating {
            v_flex().gap_1().child(label("Folder")).child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().child(Input::new(&self.folder_input).small()))
                    .child(
                        Button::new("browse-folder")
                            .icon(IconName::FolderOpen)
                            .label("Browse…")
                            .small()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.browse_folder(window, cx)),
                            ),
                    ),
            )
        } else {
            v_flex().gap_1().child(label("Folder")).child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(self.base.display().to_string()),
            )
        };
        v_flex()
            .gap_3()
            .child(folder)
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Name"))
                    .child(Input::new(&self.name_input).small()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Instructions"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child("Added to the system prompt of every thread in this project."),
                    )
                    .child(Textarea::new(&self.instructions)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label("Files"))
                    .child(files)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().child(Input::new(&self.path_input).small()))
                            .child(Button::new("add-typed").label("Add").small().on_click(
                                cx.listener(|this, _, window, cx| this.add_typed(window, cx)),
                            ))
                            .child(
                                Button::new("browse-files")
                                    .icon(IconName::FolderOpen)
                                    .label("Browse…")
                                    .small()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_files(window, cx)
                                    })),
                            ),
                    )
                    .when_some(self.message.clone(), |el, message| {
                        el.child(div().text_xs().text_color(theme.danger).child(message))
                    }),
            )
    }
}

/// A file entry resolved against the project folder.
fn project_file(folder: &Path, file: &Path) -> PathBuf {
    if file.is_absolute() {
        file.to_path_buf()
    } else {
        folder.join(file)
    }
}

#[cfg(test)]
mod tests {
    use super::{PROJECT_FILE_MAX_BYTES, Path, PathBuf, chosen_folder, file_status, stored_path};

    #[test]
    fn the_new_project_folder_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("app")).unwrap();
        std::fs::write(dir.path().join("f.txt"), "x").unwrap();
        assert_eq!(
            chosen_folder(dir.path(), " app "),
            Ok(dir.path().join("app").canonicalize().unwrap())
        );
        assert!(chosen_folder(dir.path(), "").is_err());
        assert!(
            chosen_folder(dir.path(), "f.txt")
                .unwrap_err()
                .contains("not a folder")
        );
        assert!(
            chosen_folder(dir.path(), "none")
                .unwrap_err()
                .contains("not found")
        );
    }

    #[test]
    fn paths_inside_the_project_are_stored_relative() {
        let project = Path::new("/work/app");
        assert_eq!(
            stored_path(project, Path::new("/work/app/docs/spec.md")),
            PathBuf::from("docs/spec.md")
        );
        assert_eq!(
            stored_path(project, Path::new("/elsewhere/notes.md")),
            PathBuf::from("/elsewhere/notes.md")
        );
    }

    #[test]
    fn file_status_reports_size_and_problems() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("a.md");
        std::fs::write(&small, "hello").unwrap();
        assert_eq!(file_status(&small), (true, qt_core::util::human_bytes(5)));
        let big = dir.path().join("b.md");
        std::fs::write(&big, vec![b'x'; PROJECT_FILE_MAX_BYTES + 1]).unwrap();
        assert!(file_status(&big).1.contains("used"));
        assert_eq!(
            file_status(&dir.path().join("none")),
            (false, "not found".into())
        );
        assert_eq!(file_status(dir.path()), (false, "not a file".into()));
    }
}
