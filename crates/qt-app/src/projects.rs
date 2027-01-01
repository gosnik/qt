//! Project configuration panel.
//!
//! Disk access and SSH requests are sent to the runtime.  The panel only
//! owns draft fields and consumes their results on egui's drawing thread.

pub(crate) mod picker;
mod ssh_picker;
use std::{path::PathBuf, sync::Arc};

use async_channel::{Receiver, Sender};
use egui::RichText;
use qt_core::{
    projects::{Project, ProjectStore, ProjectSubagent},
    ssh::{RemoteFolders, SshConfig, SshConnection, SshProject},
};
use qt_runtime::Runtime;

pub(crate) use qt_core::projects::ProjectCatalog as Catalog;

// ProjectStore uses filesystem locks, canonicalization and synchronous I/O.
// Keep each mutation and its following catalog read on the same worker.
async fn project_worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(format!("Project worker stopped: {error}")))
}

enum Event {
    Verified {
        generation: u64,
        result: Result<(String, Catalog), String>,
    },
    Loaded {
        generation: u64,
        result: Result<Vec<Project>, String>,
    },
    Saved {
        generation: u64,
        result: Result<Catalog, String>,
        created: Option<PathBuf>,
        active_ssh: Option<SshProject>,
    },
    Folders {
        generation: u64,
        config: SshConfig,
        result: Result<RemoteFolders, String>,
    },
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Section {
    #[default]
    General,
    Files,
    Subagents,
}

#[derive(Clone, Default)]
struct References {
    paths: Vec<PathBuf>,
    status: Vec<String>,
    pending: Option<Receiver<Vec<String>>>,
}

impl References {
    fn refresh(&mut self, ui: &egui::Ui, runtime: &Runtime, folder: &str, files: &[String]) {
        let base = qt_core::util::resolve_path(runtime.engine().cwd(), folder);
        let paths: Vec<_> = files.iter().map(|file| base.join(file)).collect();
        if paths != self.paths {
            self.paths.clone_from(&paths);
            self.status.clear();
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx);
            let ctx = ui.ctx().clone();
            drop(runtime.engine().spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    paths
                        .iter()
                        .map(|path| match std::fs::metadata(path) {
                            Ok(meta) if !meta.is_file() => "Not a file".into(),
                            Ok(meta)
                                if meta.len()
                                    > qt_core::projects::PROJECT_FILE_MAX_BYTES as u64 =>
                            {
                                format!("{} bytes · first 100 KiB only", meta.len())
                            }
                            Ok(meta) => format!("{} bytes", meta.len()),
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Missing".into(),
                            Err(_) => "Unavailable".into(),
                        })
                        .collect()
                })
                .await;
                if let Ok(status) = result {
                    let _ = tx.send(status).await;
                }
                drop(tx);
                ctx.request_repaint();
            }));
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(status) => self.status = status,
                Err(async_channel::TryRecvError::Closed) => {
                    self.status = vec!["Unavailable".into(); files.len()]
                }
                Err(async_channel::TryRecvError::Empty) => return,
            }
            self.pending = None;
        }
    }
}

#[derive(Clone, Default)]
struct Draft {
    section: Section,
    references: References,
    editing: Option<Project>,
    local_identity: Option<String>,
    path: String,
    folder_picker: picker::Picker,
    files_picker: picker::Picker,
    name: String,
    instructions: String,
    files: Vec<String>,
    file: String,
    subagents: Vec<ProjectSubagent>,
    model_filter: String,
    ssh: bool,
    host: String,
    port: String,
    user: String,
    identity: String,
    folder: String,
}

impl Draft {
    fn from_project(project: Option<Project>) -> Self {
        let Some(project) = project else {
            return Self::default();
        };
        let mut draft = Self {
            path: project.path.display().to_string(),
            name: project.name.clone(),
            instructions: project.instructions.clone(),
            files: project
                .files
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
            subagents: project.subagents.clone(),
            editing: Some(project.clone()),
            ..Self::default()
        };
        if let Some(ssh) = project.ssh {
            draft.ssh = true;
            draft.host = ssh.config.host;
            draft.port = ssh.config.port.to_string();
            draft.user = ssh.config.user;
            draft.identity = ssh
                .config
                .identity_file
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            draft.folder = ssh.folder;
        }
        draft
    }

    fn config(&self, base: &std::path::Path) -> Result<SshConfig, String> {
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .map_err(|_| "SSH port must be a number from 1 to 65535.".to_string())?;
        let identity = self.identity.trim();
        let config = SshConfig {
            host: self.host.trim().to_string(),
            port,
            user: self.user.trim().to_string(),
            identity_file: (!identity.is_empty())
                .then(|| qt_core::util::resolve_path(base, identity)),
        };
        config.validate().map_err(|error| error.to_string())?;
        Ok(config)
    }
}

/// Editable project settings, including SSH workspace setup and browsing.
pub struct Projects {
    runtime: Runtime,
    projects: Vec<Project>,
    pub(crate) remove_request: Option<Project>,
    pub(crate) created: Option<PathBuf>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    draft: Option<Draft>,
    folders: Option<RemoteFolders>,
    remote_picker: ssh_picker::Picker,
    connection: Option<(SshConfig, Arc<SshConnection>)>,
    loading_folders: bool,
    folder_generation: u64,
    mutation_generation: u64,
    saving: bool,
    notice: Option<String>,
}

impl Projects {
    pub fn new(runtime: Runtime) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        let panel = Self {
            runtime,
            projects: Vec::new(),
            remove_request: None,
            created: None,
            sender,
            receiver,
            draft: None,
            folders: None,
            remote_picker: Default::default(),
            connection: None,
            loading_folders: false,
            folder_generation: 0,
            mutation_generation: 0,
            saving: false,
            notice: None,
        };
        panel.load();
        panel
    }

    fn load(&self) {
        let store = ProjectStore::new(self.runtime.agent_home());
        let sender = self.sender.clone();
        drop(self.runtime.engine().spawn(async move {
            let result = project_worker(move || Ok(store.catalog().rows)).await;
            let _ = sender
                .send(Event::Loaded {
                    generation: 0,
                    result,
                })
                .await;
        }));
    }

    fn poll(&mut self) -> Option<Catalog> {
        let mut changed = None;
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Verified { generation, result } => {
                    if generation == self.folder_generation
                        && let Some(draft) = &mut self.draft
                    {
                        self.loading_folders = false;
                        match result {
                            Ok((identity, catalog)) => {
                                draft.local_identity = Some(identity);
                                changed = Some(catalog);
                            }
                            Err(error) => self.notice = Some(error),
                        }
                    }
                }
                Event::Loaded { generation, result } if generation == self.mutation_generation => {
                    match result {
                        Ok(projects) => {
                            self.projects = projects;
                            self.notice = None;
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                Event::Saved {
                    generation,
                    result,
                    created,
                    active_ssh,
                } if generation == self.mutation_generation => match result {
                    Ok(projects) => {
                        if let Some(project) = active_ssh
                            && let Err(error) = self.runtime.engine().update_ssh_project(project)
                        {
                            self.notice = Some(format!(
                                "Project settings were saved, but the active SSH workspace could not switch: {error}"
                            ));
                            self.saving = false;
                            continue;
                        }
                        self.created = created;
                        self.projects = projects.rows.clone();
                        changed = Some(projects);
                        self.draft = None;
                        self.folders = None;
                        self.remote_picker = Default::default();
                        self.folder_generation = self.folder_generation.wrapping_add(1);
                        self.loading_folders = false;
                        self.notice = None;
                        self.saving = false;
                    }
                    Err(error) => {
                        self.notice = Some(error);
                        self.saving = false;
                        self.loading_folders = false;
                    }
                },
                Event::Folders {
                    generation,
                    config,
                    result,
                } if generation == self.folder_generation
                    && self
                        .draft
                        .as_ref()
                        .and_then(|draft| draft.config(self.runtime.engine().cwd()).ok())
                        .as_ref()
                        == Some(&config) =>
                {
                    self.loading_folders = false;
                    match result {
                        Ok(folders) => {
                            self.remote_picker.path = folders.path.clone();
                            self.folders = Some(folders);
                            self.remote_picker.error = None;
                        }
                        Err(error) => {
                            self.remote_picker.error =
                                Some(format!("Could not list remote folders: {error}"));
                        }
                    }
                }
                Event::Folders { generation, .. } if generation == self.folder_generation => {
                    self.loading_folders = false;
                }
                Event::Saved { .. } | Event::Folders { .. } | Event::Loaded { .. } => {}
            }
        }
        changed
    }

    fn save(&mut self) {
        if self.saving {
            return;
        }
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let base = self.runtime.engine().cwd().to_path_buf();
        let editing = draft.editing.clone();
        if editing
            .as_ref()
            .is_some_and(|project| project.ssh.is_some())
            && !draft.ssh
        {
            self.notice = Some("SSH projects cannot be converted to local projects. Add the local folder separately.".into());
            return;
        }
        if draft.ssh {
            if self.runtime.engine().is_offline() {
                self.notice = Some("SSH projects require a network connection.".into());
                return;
            }
            let config = match draft.config(&base) {
                Ok(config) => config,
                Err(error) => {
                    self.notice = Some(error);
                    return;
                }
            };
            let folder = draft.folder.trim().to_string();
            let name = draft.name.clone();
            let instructions = draft.instructions.clone();
            let subagents = draft.subagents.clone();
            let active_ssh = editing
                .as_ref()
                .filter(|project| project.path == self.runtime.engine().cwd())
                .and_then(|project| {
                    let requested = SshProject {
                        config: config.clone(),
                        folder: folder.clone(),
                    };
                    (project.ssh.as_ref() != Some(&requested)).then_some(requested)
                });
            if active_ssh.is_some()
                && let Err(error) = self.runtime.engine().check_ssh_target_change()
            {
                self.notice = Some(error.to_string());
                return;
            }
            let connection = self.connection_for(config.clone());
            let sender = self.sender.clone();
            let runtime = self.runtime.clone();
            self.mutation_generation = self.mutation_generation.wrapping_add(1);
            let generation = self.mutation_generation;
            self.saving = true;
            drop(self.runtime.engine().spawn(async move {
                let result = async {
                    let folder = connection
                        .resolve_folder(&folder)
                        .await
                        .map_err(|e| format!("{e:#}"))?;
                    let active_ssh = active_ssh.map(|project| SshProject {
                        config: project.config,
                        folder: folder.clone(),
                    });
                    let store = ProjectStore::new(runtime.agent_home());
                    project_worker(move || {
                        if let Some(project) = editing {
                            store.update_ssh(
                                &project.path,
                                config,
                                folder,
                                &name,
                                &instructions,
                                subagents,
                            )
                        } else {
                            store.configure_ssh(config, folder, &name, &instructions, subagents)
                        }
                        .map_err(|e| e.to_string())?;
                        Ok((store.catalog(), active_ssh))
                    })
                    .await
                }
                .await;
                let (result, active_ssh) = match result {
                    Ok((projects, active_ssh)) => (Ok(projects), active_ssh),
                    Err(error) => (Err(error), None),
                };
                let _ = sender
                    .send(Event::Saved {
                        generation,
                        result,
                        created: None,
                        active_ssh,
                    })
                    .await;
            }));
        } else {
            if draft.path.trim().is_empty() {
                self.notice = Some("Choose an existing project folder.".into());
                return;
            }
            let identity = draft.local_identity.clone();
            let path = editing
                .as_ref()
                .map(|p| p.path.clone())
                .unwrap_or_else(|| qt_core::util::resolve_path(&base, draft.path.trim()));
            let name = draft.name.clone();
            let instructions = draft.instructions.clone();
            let files = draft.files.iter().map(PathBuf::from).collect();
            let subagents = draft.subagents.clone();
            let sender = self.sender.clone();
            let store = ProjectStore::new(self.runtime.agent_home());
            self.mutation_generation = self.mutation_generation.wrapping_add(1);
            let generation = self.mutation_generation;
            self.saving = true;
            drop(self.runtime.engine().spawn(async move {
                let result = project_worker(move || {
                    let creating = editing.is_none();
                    let path = path
                        .canonicalize()
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    let proposed = Project {
                        path: path.clone(),
                        name,
                        instructions,
                        files,
                        subagents,
                        ssh: None,
                    };
                    match editing {
                        None => store.create_local(proposed),
                        Some(expected) => store.edit_local(
                            &expected,
                            identity.as_deref().unwrap_or_default(),
                            proposed,
                        ),
                    }
                    .map_err(|e| e.to_string())?;
                    Ok((store.catalog(), creating.then_some(path)))
                })
                .await;
                let (result, created) = match result {
                    Ok((catalog, created)) => (Ok(catalog), created),
                    Err(error) => (Err(error), None),
                };
                let _ = sender
                    .send(Event::Saved {
                        generation,
                        result,
                        created,
                        active_ssh: None,
                    })
                    .await;
            }));
        }
    }

    pub(crate) fn has_pending_edit(&self) -> bool {
        self.saving || self.draft.is_some()
    }

    pub(crate) fn sync_catalog(&mut self, catalog: &Catalog) {
        self.projects.clone_from(&catalog.rows);
        if !self.saving {
            self.mutation_generation = self.mutation_generation.wrapping_add(1);
        }
    }

    pub(crate) fn begin(&mut self, project: Option<Project>) {
        if self.saving || self.draft.is_some() {
            return;
        }
        self.folders = None;
        self.remote_picker = Default::default();
        self.loading_folders = false;
        self.folder_generation = self.folder_generation.wrapping_add(1);
        self.notice = None;
        if let Some(local) = project.as_ref().filter(|p| p.ssh.is_none()) {
            // Bind even a legacy row before enabling Save. Never infer ownership
            // from a path when the same folder name has since been reused.
            self.loading_folders = true;
            let path = local.path.clone();
            let generation = self.folder_generation;
            let sender = self.sender.clone();
            let store = ProjectStore::new(self.runtime.agent_home());
            self.runtime.engine().spawn(async move {
                let result = project_worker(move || {
                    let identity = store
                        .registered_project_identity(&path)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "This project changed. Reopen its settings.".to_owned())?;
                    Ok((identity, store.catalog()))
                })
                .await;
                let _ = sender.send(Event::Verified { generation, result }).await;
            });
        }
        self.draft = Some(Draft::from_project(project));
    }

    fn connection_for(&mut self, config: SshConfig) -> Arc<SshConnection> {
        if let Some((previous, connection)) = &self.connection
            && previous == &config
        {
            return connection.clone();
        }
        let connection = Arc::new(SshConnection::new(config.clone()));
        self.connection = Some((config, connection.clone()));
        connection
    }

    /// Draw the panel. A returned list has been durably saved and should
    /// replace the shell's project list.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Catalog> {
        let changed = self.poll();
        if self.loading_folders || self.saving {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("Projects");
            if ui.button("Add project").clicked() {
                self.begin(None);
            }
        });
        ui.weak("Project instructions and files are added to every thread in that workspace.");
        if let Some(notice) = &self.notice {
            ui.colored_label(ui.visuals().error_fg_color, notice);
        }
        ui.separator();
        let rows = self.projects.clone();
        egui::ScrollArea::vertical()
            .id_salt("project-list")
            .show(ui, |ui| {
                for project in rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.strong(&project.name);
                            if let Some(ssh) = &project.ssh {
                                ui.weak(format!(
                                    "{}@{}:{} · {}",
                                    ssh.config.user, ssh.config.host, ssh.config.port, ssh.folder
                                ));
                            } else {
                                ui.weak(project.path.display().to_string());
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !self.saving && project.path != self.runtime.engine().cwd(),
                                    egui::Button::new("Remove"),
                                )
                                .clicked()
                            {
                                self.remove_request = Some(project.clone());
                            }
                            if ui
                                .add_enabled(!self.saving, egui::Button::new("Settings"))
                                .clicked()
                            {
                                self.begin(Some(project.clone()));
                            }
                        });
                    });
                    ui.separator();
                }
            });
        self.modal(ui.ctx());
        changed
    }

    fn modal(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.draft.take() else {
            return;
        };
        let mut keep = true;
        let title = if draft.editing.is_some() {
            "Project settings"
        } else {
            "Add project"
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut draft.section, Section::General, "General");
                    if !draft.ssh
                        && ui
                            .selectable_value(&mut draft.section, Section::Files, "Files")
                            .clicked()
                    {
                        draft.references = References::default();
                    }
                    ui.selectable_value(&mut draft.section, Section::Subagents, "Subagents");
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("project-section", draft.section as u8))
                    .max_height((ctx.content_rect().height() - 210.).max(130.))
                    .show(ui, |ui| {
                        ui.set_min_width(480.);
                        match draft.section {
                            Section::General => self.general(ui, &mut draft),
                            Section::Files => self.reference_files(ui, &mut draft),
                            Section::Subagents => self.subagents(ui, &mut draft),
                        }
                    });
                ui.separator();
                if let Some(notice) = &self.notice {
                    ui.colored_label(ui.visuals().error_fg_color, notice);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!self.saving, egui::Button::new("Cancel"))
                        .clicked()
                    {
                        keep = false;
                        self.folders = None;
                        self.remote_picker = Default::default();
                        self.folder_generation = self.folder_generation.wrapping_add(1);
                        self.loading_folders = false;
                        self.notice = None;
                    }
                    if ui
                        .add_enabled(
                            !self.loading_folders
                                && !self.saving
                                && (draft.ssh
                                    || draft.editing.is_none()
                                    || draft.local_identity.is_some()),
                            egui::Button::new(RichText::new("Save").strong()),
                        )
                        .clicked()
                    {
                        self.draft = Some(draft.clone());
                        self.save();
                    }
                });
            });
        if keep {
            self.draft = Some(draft);
        }
        self.remote_picker_ui(ctx);
    }

    fn general(&mut self, ui: &mut egui::Ui, draft: &mut Draft) {
        if ui
            .add_enabled(
                draft.editing.is_none(),
                egui::Checkbox::new(&mut draft.ssh, "Use SSH remote"),
            )
            .changed()
        {
            draft.folder_picker = Default::default();
            draft.files_picker = Default::default();
        }
        if let Some(existing) = draft.editing.as_ref().filter(|_| !draft.ssh) {
            ui.label(existing.path.display().to_string());
        } else if !draft.ssh {
            ui.label("Folder");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut draft.path)
                        .desired_width(386.)
                        .hint_text("Project folder"),
                );
                if let Some(path) = draft.folder_picker.button(ui, picker::Kind::Folder).pop() {
                    draft.path = path;
                }
            });
        }
        ui.label("Display name");
        ui.add(
            egui::TextEdit::singleline(&mut draft.name)
                .desired_width(480.)
                .hint_text("Defaults to folder name"),
        );
        if draft.ssh {
            ui.separator();
            ui.label("SSH connection");
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut draft.user).hint_text("username"));
                ui.add(egui::TextEdit::singleline(&mut draft.host).hint_text("host.example.com"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.port)
                        .desired_width(70.)
                        .hint_text("22"),
                );
            });
            ui.add(
                egui::TextEdit::singleline(&mut draft.identity)
                    .desired_width(480.)
                    .hint_text("Identity file (uses SSH agent/default keys when blank)"),
            );
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut draft.folder)
                        .desired_width(370.)
                        .hint_text("Remote folder"),
                );
                if ui
                    .add_enabled(
                        !self.loading_folders && !self.saving,
                        egui::Button::new("Browse remote…"),
                    )
                    .clicked()
                {
                    let path = draft.folder.clone();
                    self.draft = Some(draft.clone());
                    self.open_remote_picker(path);
                }
            });
        }
        ui.separator();
        ui.label("Instructions");
        ui.add(
            egui::TextEdit::multiline(&mut draft.instructions)
                .desired_width(480.)
                .desired_rows(5)
                .hint_text("Conventions, tone, and things to avoid…"),
        );
    }

    fn reference_files(&mut self, ui: &mut egui::Ui, draft: &mut Draft) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Reference files");
            if ui.small_button("Refresh").clicked() {
                draft.references = References::default();
            }
            if !draft.ssh {
                for path in draft.files_picker.button(ui, picker::Kind::Files) {
                    if !draft.files.contains(&path) {
                        draft.files.push(path);
                    }
                }
            }
        });
        ui.weak("Readable text is included with every request in this project.");
        if draft.path.trim().is_empty() {
            ui.weak("Choose a folder in General to check relative paths.");
            draft.references = References::default();
        } else {
            draft
                .references
                .refresh(ui, &self.runtime, draft.path.trim(), &draft.files);
        }
        let mut remove_file = None;
        for (index, file) in draft.files.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(file);
                if let Some(status) = draft.references.status.get(index) {
                    ui.weak(status);
                } else if draft.references.pending.is_some() {
                    ui.spinner();
                }
                if ui.small_button("×").clicked() {
                    remove_file = Some(index);
                }
            });
        }
        if let Some(index) = remove_file {
            draft.files.remove(index);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut draft.file)
                    .desired_width(370.)
                    .hint_text("Path relative to project folder or absolute"),
            );
            if ui.button("Add file").clicked() && !draft.file.trim().is_empty() {
                let file = draft.file.trim().to_string();
                if !draft.files.contains(&file) {
                    draft.files.push(file);
                }
                draft.file.clear();
            }
        });
    }

    fn subagents(&mut self, ui: &mut egui::Ui, draft: &mut Draft) {
        ui.weak("Choose a model for each project subagent.");
        let mut remove_agent = None;
        for (index, agent) in draft.subagents.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut agent.name).hint_text("Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut agent.model).hint_text("Model or custom ID"),
                );
                ui.menu_button("Choose model", |ui| {
                    ui.text_edit_singleline(&mut draft.model_filter);
                    let mut models = self.runtime.engine().known_models();
                    models.extend(self.runtime.engine().cached_models());
                    let ready: std::collections::HashSet<_> = self
                        .runtime
                        .engine()
                        .providers()
                        .into_iter()
                        .filter(|p| p.is_ready())
                        .map(|p| p.id)
                        .collect();
                    models.retain(|m| ready.contains(&m.provider));
                    let mut ids: Vec<_> =
                        models.iter().map(|m| m.model_ref().to_string()).collect();
                    ids.sort();
                    ids.dedup();
                    let query = draft.model_filter.to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for id in ids.iter().filter(|id| id.to_lowercase().contains(&query)) {
                                if ui.selectable_label(agent.model == *id, id).clicked() {
                                    agent.model = id.clone();
                                    ui.close();
                                }
                            }
                        });
                });
                if ui
                    .add_enabled(
                        !agent.name.trim().is_empty(),
                        egui::Button::new("Add to instructions"),
                    )
                    .clicked()
                {
                    if !draft.instructions.is_empty() {
                        draft.instructions.push('\n');
                    }
                    draft.section = Section::General;
                    draft.instructions.push_str(&format!(
                        "Use the {} subagent for '<insert what here>'.",
                        agent.name.trim()
                    ));
                }
                if ui.small_button("×").clicked() {
                    remove_agent = Some(index);
                }
            });
        }
        if let Some(index) = remove_agent {
            draft.subagents.remove(index);
        }
        if ui.button("Add subagent").clicked() {
            draft.subagents.push(ProjectSubagent::default());
        }
    }
}
