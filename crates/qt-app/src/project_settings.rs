//! Project settings (the ChatGPT desktop app's project dialog), split into
//! General, Files and Subagents tabs: the folder (when creating a project),
//! a display name, instructions added to the system prompt of every thread
//! in the folder, files whose contents are added as project context, and
//! named subagents with their models. Saved in `projects.json` by the shell.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, IndexPath, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::Engine;
use qt_core::projects::{PROJECT_FILE_MAX_BYTES, Project, ProjectSubagent, project_name};
use qt_core::ssh::{SshConfig, SshConnection, SshProject};

use crate::model_picker::ModelItem;

mod remote_folder_picker;
use remote_folder_picker::RemoteFolderPicker;

/// What the dialog saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectValues {
    pub folder: PathBuf,
    /// Blank for the folder name.
    pub name: String,
    pub instructions: String,
    pub files: Vec<PathBuf>,
    /// Configured subagent name/model pairs.
    pub subagents: Vec<ProjectSubagent>,
    /// Remote execution configuration. When present, `folder` is only the
    /// shell's local project identity; tools use this remote folder instead.
    pub ssh: Option<SshProject>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectTab {
    General,
    Files,
    Subagents,
}

impl ProjectTab {
    const ALL: [ProjectTab; 3] = [Self::General, Self::Files, Self::Subagents];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Files => "Files",
            Self::Subagents => "Subagents",
        }
    }
}

type ModelSelect = SelectState<SearchableVec<ModelItem>>;

struct SubagentRow {
    id: usize,
    name: Entity<InputState>,
    model: Entity<ModelSelect>,
}

/// The placeholder instruction inserted by "Add to instructions".
pub fn subagent_instruction(name: &str) -> String {
    format!("Use the {} subagent for '<insert what here>'.", name.trim())
}

/// Append `instruction` to existing project instructions on its own line.
pub fn append_instruction(existing: &str, instruction: &str) -> String {
    let existing = existing.trim_end();
    if existing.is_empty() {
        instruction.to_string()
    } else {
        format!("{existing}\n{instruction}")
    }
}

fn model_choices_from(engine: &Engine, models: Vec<(String, String)>) -> Vec<ModelItem> {
    let mut items: Vec<ModelItem> = models
        .into_iter()
        .map(|(value, title)| ModelItem {
            title: title.into(),
            value: value.into(),
            context_window: None,
        })
        .collect();
    for info in engine.known_models() {
        let value = info.model_ref().to_string();
        if items.iter().any(|item| item.value.as_ref() == value) {
            continue;
        }
        let label = engine
            .provider(&info.provider)
            .map(|provider| provider.label)
            .unwrap_or_else(|| info.provider.clone());
        items.push(ModelItem::from_info(&info, &label));
    }
    items
}

fn build_subagent_row(
    id: usize,
    name: &str,
    model: Option<&str>,
    choices: &[ModelItem],
    window: &mut Window,
    cx: &mut Context<ProjectSettings>,
) -> SubagentRow {
    let mut items = choices.to_vec();
    if let Some(model) = model.filter(|model| !model.is_empty())
        && !items.iter().any(|item| item.value.as_ref() == model)
    {
        items.push(ModelItem {
            title: model.to_string().into(),
            value: model.to_string().into(),
            context_window: None,
        });
    }
    let selected = model.and_then(|model| {
        items
            .iter()
            .position(|item| item.value.as_ref() == model)
            .map(IndexPath::new)
    });
    let name_input = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder("Subagent name");
        if !name.is_empty() {
            state.set_value(name.to_string(), window, cx);
        }
        state
    });
    let model_select = cx.new(|cx| {
        SelectState::new(SearchableVec::new(items), selected, window, cx).searchable(true)
    });
    SubagentRow {
        id,
        name: name_input,
        model: model_select,
    }
}

/// Called with the values when the user saves; an error keeps the dialog
/// open and is shown in it.
pub type SaveHandler = Rc<dyn Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String>>;

pub struct ProjectSettings {
    /// The project folder when editing; the folder a typed relative path is
    /// resolved against when creating.
    base: PathBuf,
    creating: bool,
    tab: ProjectTab,
    model_choices: Vec<ModelItem>,
    subagent_rows: Vec<SubagentRow>,
    next_subagent_id: usize,
    notice: Option<String>,
    folder_input: Entity<InputState>,
    name_input: Entity<InputState>,
    instructions: Entity<TextareaState>,
    path_input: Entity<InputState>,
    files: Vec<PathBuf>,
    engine: Engine,
    ssh_enabled: bool,
    ssh_host: Entity<InputState>,
    ssh_port: Entity<InputState>,
    ssh_user: Entity<InputState>,
    ssh_identity: Entity<InputState>,
    ssh_folder: Entity<InputState>,
    validating_folder: bool,
    dialog_open: Arc<AtomicBool>,
    /// Reused by repeated browsing within this dialog, so choosing deeper
    /// directories does not renegotiate SSH authentication each time.
    ssh_connection: Option<(SshConfig, Arc<SshConnection>)>,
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
        engine: Engine,
        models: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let creating = project.is_none();
        let model_choices = model_choices_from(&engine, models);
        let mut subagent_rows = Vec::new();
        let mut next_subagent_id = 0;
        if let Some(project) = project {
            for pair in &project.subagents {
                let id = next_subagent_id;
                next_subagent_id += 1;
                subagent_rows.push(build_subagent_row(
                    id,
                    &pair.name,
                    Some(&pair.model),
                    &model_choices,
                    window,
                    cx,
                ));
            }
        }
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
        let ssh = project.and_then(|project| project.ssh.as_ref());
        let ssh_host = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("host.example.com");
            if let Some(ssh) = ssh {
                state.set_value(ssh.config.host.clone(), window, cx);
            }
            state
        });
        let ssh_port = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("22");
            if let Some(ssh) = ssh {
                state.set_value(ssh.config.port.to_string(), window, cx);
            }
            state
        });
        let ssh_user = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("username");
            if let Some(ssh) = ssh {
                state.set_value(ssh.config.user.clone(), window, cx);
            }
            state
        });
        let ssh_identity = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Default SSH agent/keys");
            if let Some(path) = ssh.and_then(|ssh| ssh.config.identity_file.as_ref()) {
                state.set_value(path.display().to_string(), window, cx);
            }
            state
        });
        let ssh_folder = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("Remote folder (empty for home)");
            if let Some(ssh) = ssh {
                state.set_value(ssh.folder.clone(), window, cx);
            }
            state
        });
        // File statuses depend on the folder.
        let subscriptions = vec![
            cx.subscribe(&folder_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.message = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&ssh_folder, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.message = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            base,
            creating,
            tab: ProjectTab::General,
            model_choices,
            subagent_rows,
            next_subagent_id,
            notice: None,
            folder_input,
            name_input,
            instructions,
            path_input,
            files: project.map(|p| p.files.clone()).unwrap_or_default(),
            engine,
            ssh_enabled: ssh.is_some(),
            ssh_host,
            ssh_port,
            ssh_user,
            ssh_identity,
            ssh_folder,
            validating_folder: false,
            dialog_open: Arc::new(AtomicBool::new(true)),
            ssh_connection: None,
            message: None,
            _subscriptions: subscriptions,
        }
    }

    /// Edit the settings of `project` in a dialog.
    pub fn edit(
        project: Project,
        engine: Engine,
        models: Vec<(String, String)>,
        on_save: impl Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("{} — project settings", project.name);
        let view = cx.new(|cx| {
            Self::new(
                project.path.clone(),
                Some(&project),
                engine,
                models,
                window,
                cx,
            )
        });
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
        engine: Engine,
        models: Vec<(String, String)>,
        on_save: impl Fn(ProjectValues, &mut Window, &mut App) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = cx.new(|cx| Self::new(base, None, engine, models, window, cx));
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
        let dialog_open = view.read(cx).dialog_open.clone();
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
                    if enter_view.read(cx).ssh_enabled {
                        Self::validate_and_save(&enter_view, &enter_save, window, cx);
                        return false;
                    }
                    Self::save(&enter_view, &enter_save, None, window, cx)
                })
                .on_close({
                    let dialog_open = dialog_open.clone();
                    move |_, _, _| dialog_open.store(false, Ordering::Release)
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
                                if save_view.read(cx).ssh_enabled {
                                    Self::validate_and_save(&save_view, &save, window, cx);
                                } else if Self::save(&save_view, &save, None, window, cx) {
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
    }

    /// Hand the values to `on_save`; false (and the problem shown) when
    /// they are not valid or saving failed.
    fn save(
        view: &Entity<Self>,
        on_save: &SaveHandler,
        remote_folder: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let result = view.read(cx).values(cx).and_then(|mut values| {
            if let (Some(ssh), Some(folder)) = (values.ssh.as_mut(), remote_folder) {
                ssh.folder = folder;
            }
            on_save(values, window, cx)
        });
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

    /// Resolve even a manually typed remote path before persisting it. This
    /// keeps the modal open while the SSH request runs on the engine runtime.
    fn validate_and_save(
        view: &Entity<Self>,
        on_save: &SaveHandler,
        window: &mut Window,
        cx: &mut App,
    ) {
        if view.read(cx).validating_folder {
            return;
        }
        let (config, folder, engine, connection) = match view.read(cx).values(cx) {
            Ok(values) => {
                let ssh = values.ssh.expect("SSH validation only runs in SSH mode");
                let connection =
                    view.read(cx)
                        .ssh_connection
                        .as_ref()
                        .and_then(|(previous, connection)| {
                            (previous == &ssh.config).then(|| connection.clone())
                        });
                (
                    ssh.config,
                    ssh.folder,
                    view.read(cx).engine.clone(),
                    connection,
                )
            }
            Err(message) => {
                view.update(cx, |this, cx| {
                    this.message = Some(message);
                    cx.notify();
                });
                return;
            }
        };
        let connection = connection.unwrap_or_else(|| Arc::new(SshConnection::new(config.clone())));
        view.update(cx, |this, cx| {
            this.validating_folder = true;
            this.message = None;
            this.ssh_connection = Some((config.clone(), connection.clone()));
            cx.notify();
        });
        let requested_folder = folder.clone();
        let resolved =
            engine.spawn(async move { connection.resolve_folder(&requested_folder).await });
        let on_save = on_save.clone();
        let save_view = view.clone();
        window
            .spawn(cx, async move |cx| {
                let result = resolved.await;
                let _ = cx.update(|window, cx| {
                    let verified = save_view.update(cx, |this, cx| {
                        this.validating_folder = false;
                        cx.notify();
                        if !this.dialog_open.load(Ordering::Acquire)
                            || !this.ssh_enabled
                            || this.ssh_config(cx).ok().as_ref() != Some(&config)
                            || this.ssh_folder.read(cx).value().trim() != folder
                        {
                            return None;
                        }
                        match result {
                            Ok(Ok(folder)) => Some(folder),
                            Ok(Err(err)) => {
                                this.message =
                                    Some(format!("Could not open remote folder: {err:#}"));
                                None
                            }
                            Err(err) => {
                                this.message = Some(format!(
                                    "Remote folder request ended unexpectedly: {err}"
                                ));
                                None
                            }
                        }
                    });
                    if let Some(folder) = verified
                        && Self::save(&save_view, &on_save, Some(folder), window, cx)
                    {
                        window.close_dialog(cx);
                    }
                });
            })
            .detach();
    }

    /// The project folder: fixed when editing, typed when creating.
    fn folder(&self, cx: &App) -> Result<PathBuf, String> {
        // SSH projects are assigned a stable local identity by ProjectStore;
        // the remote directory is validated separately.
        if self.ssh_enabled {
            return Ok(self.base.clone());
        }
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
        let ssh = if self.ssh_enabled {
            Some(SshProject {
                config: self.ssh_config(cx)?,
                folder: self.ssh_folder.read(cx).value().trim().to_string(),
            })
        } else {
            None
        };
        Ok(ProjectValues {
            folder: self.folder(cx)?,
            name: self.name_input.read(cx).value().trim().to_string(),
            instructions: self.instructions.read(cx).value().to_string(),
            files: self.files.clone(),
            subagents: self.subagent_values(cx)?,
            ssh,
        })
    }

    fn subagent_values(&self, cx: &App) -> Result<Vec<ProjectSubagent>, String> {
        let mut out: Vec<ProjectSubagent> = Vec::new();
        for row in &self.subagent_rows {
            let name = row.name.read(cx).value().trim().to_string();
            let model = row
                .model
                .read(cx)
                .selected_value()
                .map(|value| value.to_string())
                .unwrap_or_default();
            if name.is_empty() && model.is_empty() {
                continue;
            }
            if name.is_empty() {
                return Err("Give each configured subagent a name.".into());
            }
            if model.is_empty() {
                return Err(format!("Choose a model for subagent '{name}'."));
            }
            if out.iter().any(|saved| saved.name == name) {
                return Err(format!("Subagent names must be unique: '{name}'."));
            }
            out.push(ProjectSubagent { name, model });
        }
        Ok(out)
    }

    fn ssh_config(&self, cx: &App) -> Result<SshConfig, String> {
        if self.engine.is_offline() {
            return Err("SSH folder selection requires a network connection.".into());
        }
        let host = self.ssh_host.read(cx).value().trim().to_string();
        let user = self.ssh_user.read(cx).value().trim().to_string();
        if host.is_empty() || user.is_empty() {
            return Err("Enter both an SSH host and user.".into());
        }
        let port = self
            .ssh_port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .map_err(|_| "SSH port must be a number from 1 to 65535.".to_string())?;
        let identity = self.ssh_identity.read(cx).value().trim().to_string();
        Ok(SshConfig {
            host,
            port,
            user,
            identity_file: (!identity.is_empty())
                .then(|| qt_core::util::resolve_path(&self.base, &identity)),
        })
    }

    fn browse_remote_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.validating_folder {
            return;
        }
        let config = match self.ssh_config(cx) {
            Ok(config) => config,
            Err(err) => {
                self.message = Some(err);
                cx.notify();
                return;
            }
        };
        let connection = match &self.ssh_connection {
            Some((previous, connection)) if previous == &config => connection.clone(),
            _ => {
                let connection = Arc::new(SshConnection::new(config.clone()));
                self.ssh_connection = Some((config, connection.clone()));
                connection
            }
        };
        self.message = None;
        let folder_input = self.ssh_folder.clone();
        let initial_path = folder_input.read(cx).value().trim().to_string();
        RemoteFolderPicker::open(
            self.engine.clone(),
            connection,
            initial_path,
            move |path, window, cx| {
                folder_input.update(cx, |input, cx| input.set_value(path, window, cx));
            },
            window,
            cx,
        );
        cx.notify();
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

    fn add_subagent_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_subagent_id;
        self.next_subagent_id += 1;
        let row = build_subagent_row(id, "", None, &self.model_choices, window, cx);
        self.subagent_rows.push(row);
        self.notice = None;
        self.message = None;
        cx.notify();
    }

    fn remove_subagent_row(&mut self, id: usize, cx: &mut Context<Self>) {
        self.subagent_rows.retain(|row| row.id != id);
        self.notice = None;
        self.message = None;
        cx.notify();
    }

    fn add_subagent_to_instructions(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.subagent_rows.iter().find(|row| row.id == id) else {
            return;
        };
        let name = row.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.message = Some("Name the subagent before adding it to instructions.".into());
            self.notice = None;
            cx.notify();
            return;
        }
        let instruction = subagent_instruction(&name);
        let current = self.instructions.read(cx).value().to_string();
        let next = append_instruction(&current, &instruction);
        self.instructions
            .update(cx, |state, cx| state.set_value(next, window, cx));
        self.message = None;
        self.notice = Some(format!(
            "Added the {name} instruction to the Instructions field."
        ));
        cx.notify();
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut row = h_flex().gap_1();
        for tab in ProjectTab::ALL {
            let selected = tab == self.tab;
            row = row.child(
                Button::new(SharedString::from(format!("project-tab-{}", tab.label())))
                    .label(tab.label())
                    .small()
                    .when(selected, |button| button.primary())
                    .when(!selected, |button| button.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn render_general(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let label = |text: &'static str| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let folder =
            if self.creating && !self.ssh_enabled {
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
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.browse_folder(window, cx)
                                })),
                        ),
                )
            } else {
                v_flex().gap_1().child(label("Folder")).child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(if self.ssh_enabled {
                            "Remote project".into()
                        } else {
                            self.base.display().to_string()
                        }),
                )
            };
        let mut ssh = v_flex().gap_2().when(self.creating, |el| {
            el.child(
                Switch::new("project-ssh")
                    .checked(self.ssh_enabled)
                    .label("Use SSH remote")
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.ssh_enabled = *checked;
                        this.message = None;
                        this.ssh_connection = None;
                        cx.notify();
                    })),
            )
        });
        if self.ssh_enabled {
            ssh = ssh
                .child(div().text_xs().text_color(muted).child("Tools run on this host. Authentication uses known_hosts plus your agent/default keys unless an identity file is supplied."))
                .child(h_flex().gap_2().child(div().flex_1().child(Input::new(&self.ssh_user).small())).child(div().flex_1().child(Input::new(&self.ssh_host).small())).child(div().w(px(90.)).child(Input::new(&self.ssh_port).small())))
                .child(Input::new(&self.ssh_identity).small())
                .child(h_flex().gap_2().items_center().child(div().flex_1().child(Input::new(&self.ssh_folder).small())).child(Button::new("browse-remote-folder").icon(IconName::FolderOpen).label("Browse remote…").small().disabled(self.validating_folder).on_click(cx.listener(|this, _, window, cx| this.browse_remote_folder(window, cx)))));
        }
        v_flex()
            .gap_3()
            .child(folder)
            .child(ssh)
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
    }

    fn render_files(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let label = |text: &'static str| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        if self.ssh_enabled {
            return v_flex().gap_1().child(label("Files")).child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Reference files are only available for local projects."),
            );
        }
        let base = self.file_base(cx);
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
        v_flex().gap_1().child(label("Files")).child(files).child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().child(Input::new(&self.path_input).small()))
                .child(
                    Button::new("add-typed")
                        .label("Add")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.add_typed(window, cx))),
                )
                .child(
                    Button::new("browse-files")
                        .icon(IconName::FolderOpen)
                        .label("Browse…")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.browse_files(window, cx))),
                ),
        )
    }

    fn render_subagents(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let label = |text: &'static str| {
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let mut rows = v_flex()
            .id("project-subagent-rows")
            .gap_2()
            .max_h(px(320.))
            .overflow_y_scroll();
        if self.subagent_rows.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("No subagents configured. Each name and model pair is available to the subagent tool in this project."),
            );
        }
        for row in &self.subagent_rows {
            let id = row.id;
            let name_input = row.name.clone();
            let model_select = row.model.clone();
            rows = rows.child(
                h_flex()
                    .id(("subagent-row", id))
                    .gap_2()
                    .items_center()
                    .child(div().w(px(180.)).child(Input::new(&name_input).small()))
                    .child(
                        div().flex_1().min_w_0().child(
                            Select::new(&model_select)
                                .small()
                                .placeholder("Choose a model")
                                .search_placeholder("Search local and remote models")
                                .menu_width(px(420.)),
                        ),
                    )
                    .child(
                        Button::new(("add-subagent-instructions", id))
                            .label("Add to instructions")
                            .small()
                            .tooltip("Insert a placeholder instruction for this subagent")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_subagent_to_instructions(id, window, cx)
                            })),
                    )
                    .child(
                        Button::new(("remove-subagent", id))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove_subagent_row(id, cx)),
                            ),
                    ),
            );
        }
        let mut view = v_flex()
            .gap_2()
            .child(label("Subagents"))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Named subagents for this project and the model each one uses. A name matching a built-in or discovered agent overrides its model."),
            )
            .child(rows)
            .child(
                Button::new("add-subagent-row")
                    .icon(IconName::Plus)
                    .label("Add subagent")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.add_subagent_row(window, cx))),
            );
        if let Some(notice) = &self.notice {
            view = view.child(div().text_xs().text_color(muted).child(notice.clone()));
        }
        view
    }
}

impl Render for ProjectSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = match self.tab {
            ProjectTab::General => self.render_general(cx),
            ProjectTab::Files => self.render_files(cx),
            ProjectTab::Subagents => self.render_subagents(cx),
        };
        v_flex()
            .gap_3()
            .child(self.render_tabs(cx))
            .child(div().min_h(px(220.)).child(body))
            .when_some(self.message.clone(), |el, message| {
                el.child(div().text_xs().text_color(theme.danger).child(message))
            })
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
    fn subagent_instructions_append_on_their_own_line() {
        assert_eq!(
            super::subagent_instruction("reviewer"),
            "Use the reviewer subagent for '<insert what here>'."
        );
        assert_eq!(
            super::append_instruction("", "Use the reviewer subagent for '<what>'."),
            "Use the reviewer subagent for '<what>'."
        );
        assert_eq!(
            super::append_instruction("Keep it short.\n", "Use x for '<what>'."),
            "Keep it short.\nUse x for '<what>'."
        );
    }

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
