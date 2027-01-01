mod activity;
mod atlas;
mod detached;
mod indicators;
mod palette;
mod project;
mod shortcuts;
mod themes;
mod thread_ops;
mod trail;
mod usage;
use crate::{
    layouts::{Layouts, Pane, Preset},
    navigation::History,
    projects::Catalog,
    startup::StartupAction,
};
use activity::Activity;
use async_channel::Receiver;
use egui::{Color32, Key, Modifiers, RichText};
use project::Workspace;
use qt_core::{
    projects::{self, Project, ProjectStore},
    session::SessionSummary,
};
use qt_runtime::{Runtime, initial_prompt::InitialPrompt};
use std::{path::PathBuf, sync::mpsc, thread, time::Duration};

#[derive(Clone, PartialEq, Eq)]
enum Page {
    Portfolio,
    Thread(PathBuf, String),
    Detail(PathBuf, String, Detail),
}
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Detail {
    Overview,
    Structure,
    Activity,
    Artifact(PathBuf),
    Focus(PathBuf),
}
impl Page {
    fn bind_thread(&mut self, workspace: &Workspace) {
        if let Self::Thread(_, id) | Self::Detail(_, id, _) = self {
            id.clone_from(&workspace.threads[workspace.selected].id);
        }
    }
    fn level(&self) -> usize {
        match self {
            Self::Portfolio => 0,
            Self::Thread(..) | Self::Detail(_, _, Detail::Overview) => 1,
            Self::Detail(_, _, Detail::Structure) => 2,
            Self::Detail(_, _, Detail::Activity) => 2,
            Self::Detail(_, _, Detail::Artifact(_)) => 3,
            Self::Detail(_, _, Detail::Focus(_)) => 4,
        }
    }

    fn at(level: usize, w: &Workspace) -> Option<Self> {
        let root = w.root.clone();
        let thread = w.threads[w.selected].id.clone();
        Some(match level {
            0 => Self::Portfolio,
            1 => Self::Thread(root, thread),
            2 => Self::Detail(root, thread, Detail::Activity),
            3 => Self::Detail(root, thread, Detail::Artifact(w.files.selected_path()?)),
            4 => Self::Detail(root, thread, Detail::Focus(w.files.selected_path()?)),
            _ => return None,
        })
    }
}
enum Action {
    New,
    NewInProject(PathBuf, String),
    RemoveProject(PathBuf, String),
    RemoveConfigured(Box<qt_core::projects::Project>),
    ConfigureProject(Option<PathBuf>),
    ShowChat,
    Visit(Page),
    Open(PathBuf),
    Back,
    Forward,
    Review(String, String),
    RenameThread(PathBuf, String, String),
    MoveThread(PathBuf, String),
}
enum Loaded {
    Project(Box<Workspace>, Catalog),
    Thread(qt_core::Conversation),
}
enum Write {
    ReloadSettings(qt_core::Engine),
    Theme(qt_core::Engine, Option<String>),
    Atlas(PathBuf, Box<atlas::State>),
    Layout(PathBuf, serde_json::Value),
    Trail(PathBuf, trail::Saved),
    Draft(crate::files::Checkpoint),
}
enum WriteReport {
    SettingsReloaded,
    Atlas(PathBuf, String),
    Trail(String),
    Layout(PathBuf, String),
    Recovered(PathBuf, String),
}

fn write_workspace(rx: mpsc::Receiver<Write>, report: async_channel::Sender<WriteReport>) {
    // Only the writer knows which snapshots actually reached disk. A failed
    // publication must never suppress an identical retry or the final flush.
    let mut saved_layouts = std::collections::HashMap::new();
    for job in rx {
        match job {
            Write::Theme(engine, name) => {
                let result = engine.update_settings(|settings| {
                    if let Some(name) = name {
                        settings
                            .raw_mut()
                            .insert("theme".into(), serde_json::Value::String(name));
                    } else {
                        settings.raw_mut().remove("theme");
                    }
                });
                match result {
                    Ok(()) => {
                        let _ = report.try_send(WriteReport::SettingsReloaded);
                    }
                    Err(error) => {
                        let _ = report.try_send(WriteReport::Trail(format!(
                            "Could not save theme · {error:#}"
                        )));
                    }
                }
            }
            Write::ReloadSettings(engine) => {
                engine.reload_settings();
                let _ = report.try_send(WriteReport::SettingsReloaded);
            }
            Write::Draft(draft) => draft.write(),
            Write::Atlas(path, state) => {
                if let Err(e) = state.write(&path) {
                    let _ = report.try_send(WriteReport::Atlas(
                        path,
                        format!("Could not save map · {e:#}"),
                    ));
                }
            }
            Write::Trail(path, saved) => {
                if let Err(e) = saved.write(&path) {
                    let _ = report.try_send(WriteReport::Trail(format!(
                        "Could not save navigation · {e:#}"
                    )));
                }
            }
            Write::Layout(path, data) => {
                if matches!(saved_layouts.get(&path), Some(Ok(previous)) if previous == &data) {
                    continue;
                }
                match qt_core::config::write_json_atomic(&path, &data, true) {
                    Ok(()) => {
                        if let Some(Err(message)) = saved_layouts.insert(path.clone(), Ok(data)) {
                            let _ = report.try_send(WriteReport::Recovered(path, message));
                        }
                    }
                    Err(e) => {
                        let message = format!("Could not save layout · {e}");
                        saved_layouts.insert(path.clone(), Err(message.clone()));
                        let _ = report.try_send(WriteReport::Layout(path, message));
                    }
                }
            }
        }
    }
}

struct PendingDetail {
    workspace: usize,
    history: History<Page>,
    conversation: Option<qt_core::Conversation>,
}

struct CatalogThreads {
    identity: String,
    rows: Vec<SessionSummary>,
    flags: std::collections::BTreeMap<String, qt_core::projects::ThreadFlags>,
}
type ThreadCatalog = std::collections::HashMap<PathBuf, CatalogThreads>;

pub struct Desktop {
    model_jobs: crate::model_jobs::ModelJobs,
    workflows: crate::workflow_editor::Editor,
    detached: detached::Detached,
    thread_ops: thread_ops::Operations,
    remove_project_pending: Option<(PathBuf, crate::wake::Inbox<anyhow::Result<Catalog>>)>,
    thread_catalog: ThreadCatalog,
    thread_catalog_pending: Option<mpsc::Receiver<ThreadCatalog>>,
    thread_catalog_due: std::time::Instant,
    startup_recovery: Option<StartupRecovery>,
    work: Vec<Workspace>,
    current: usize,
    projects: Catalog,
    history: History<Page>,
    trail: Option<trail::Trail>,
    pending_history: Option<History<Page>>,
    loading_thread: Option<usize>,
    detail: Option<PendingDetail>,
    loading: Option<crate::wake::Inbox<anyhow::Result<Loaded>>>,
    writer: Option<mpsc::Sender<Write>>,
    worker: Option<thread::JoinHandle<()>>,
    reports: crate::wake::Inbox<WriteReport>,
    palette: palette::Palette,
    folder: Option<String>,
    folder_picker: crate::projects::picker::Picker,
    confirm: bool,
    discard: bool,
    exit: bool,
    theme: Option<(bool, bool, bool, bool, u64)>,
    themes: themes::Themes,
    activity: Activity,
    credits: usage::Credits,
    atlas: activity::navigator::Atlas,
    map: atlas::Map,
    fonts: Option<(egui::FontDefinitions, f32)>,
}

struct StartupRecovery {
    issue: qt_core::session::SessionCwdIssue,
    initial: Option<InitialPrompt>,
    error: Option<String>,
    loading: Option<crate::wake::Inbox<anyhow::Result<Workspace>>>,
}
impl Desktop {
    pub fn new(
        runtime: Runtime,
        startup: StartupAction,
        initial: Option<InitialPrompt>,
    ) -> anyhow::Result<Self> {
        let store = ProjectStore::new(runtime.agent_home());
        let activity = Activity::new(&runtime);
        let (startup, issue) = crate::startup::defer_missing_cwd(startup, |path| {
            runtime.engine().session_cwd_issue(path)
        });
        let (initial, startup_recovery) = if let Some(issue) = issue {
            (
                None,
                Some(StartupRecovery {
                    issue,
                    initial,
                    error: None,
                    loading: None,
                }),
            )
        } else {
            (initial, None)
        };
        let appearance = runtime.engine().global_settings().gui_appearance();
        let mut first = Workspace::load(runtime, startup, std::thread::current().id())?;
        if let Some(prompt) = initial {
            first.initial(prompt);
        }
        if let Err(error) = store.add(&first.root) {
            first.notice = Some(format!("Cannot register current project · {error}"));
        }
        let projects = store.catalog();
        let mut history = History::new(Page::Thread(
            first.root.clone(),
            first.threads[0].id.clone(),
        ));
        let trail = match trail::Trail::open(&first, &projects, &mut history) {
            Ok(trail) => trail,
            Err(error) => {
                first.notice = Some(format!("Navigation history unavailable · {error:#}"));
                None
            }
        };
        let map = atlas::Map::open(&mut first);
        let (tx, rx) = mpsc::channel::<Write>();
        let (report, reports) = async_channel::unbounded();
        let worker = thread::spawn(move || write_workspace(rx, report));
        Ok(Self {
            model_jobs: Default::default(),
            workflows: Default::default(),
            detached: Default::default(),
            thread_ops: Default::default(),
            remove_project_pending: None,
            thread_catalog: Default::default(),
            thread_catalog_pending: None,
            thread_catalog_due: std::time::Instant::now(),
            startup_recovery,
            work: vec![first],
            current: 0,
            projects,
            history,
            trail,
            pending_history: None,
            loading_thread: None,
            detail: None,
            loading: None,
            writer: Some(tx),
            worker: Some(worker),
            reports: reports.into(),
            palette: Default::default(),
            folder: None,
            folder_picker: Default::default(),
            confirm: false,
            discard: false,
            exit: false,
            theme: None,
            themes: Default::default(),
            activity,
            credits: Default::default(),
            atlas: Default::default(),
            map,
            fonts: Some((
                crate::fonts::appearance::definitions(&appearance),
                appearance.zoom,
            )),
        })
    }
    pub fn title(&self) -> String {
        format!(
            "qt — {}",
            if self.history.current() == &Page::Portfolio {
                "Portfolio"
            } else {
                &self.work[self.current].name
            }
        )
    }
    pub fn exiting(&self) -> bool {
        self.exit
    }
    pub fn request_close(&mut self) {
        if self.work.iter().any(|w| w.files.dirty() || w.busy())
            || self.workflows.has_unsaved()
            || self.workflows.busy()
        {
            self.confirm = true;
        } else {
            self.exit = true;
        }
    }
    fn load(&mut self, f: impl FnOnce() -> anyhow::Result<Loaded> + Send + 'static) {
        let (tx, rx) = async_channel::bounded(1);
        self.loading = Some(rx.into());
        thread::spawn(move || {
            let _ = tx.send_blocking(f());
        });
    }
    fn load_project(&mut self, path: PathBuf, session: Option<String>) {
        self.load_project_expected(path, session, None);
    }
    fn load_project_expected(
        &mut self,
        path: PathBuf,
        session: Option<String>,
        expected_override: Option<String>,
    ) {
        let mut options = self.work[self.current].runtime.options().clone();
        let expected = expected_override.or_else(|| {
            self.projects
                .identities
                .get(&path)
                .cloned()
                .or_else(|| self.trail.as_ref().and_then(|trail| trail.expected(&path)))
        });
        let home = self.work[self.current].runtime.agent_home().clone();
        options.cwd = path;
        options.startup_migrations = false;
        let ui_thread = std::thread::current().id();
        self.load(move || {
            options.cwd = std::fs::canonicalize(options.cwd)?;
            anyhow::ensure!(options.cwd.is_dir(), "Choose a project directory");
            if let Some(identity) = &expected {
                anyhow::ensure!(
                    ProjectStore::new(&home).identity_paths().get(identity) == Some(&options.cwd),
                    "The original project is no longer available"
                );
            }
            let runtime = Runtime::build(options)?;
            // Validate before starting a remote worker or committing navigation.
            // This runs on the project loader, leaving the current editor live.
            if let Some(remote) = runtime.engine().ssh_workspace() {
                anyhow::ensure!(!runtime.engine().is_offline(), "SSH requires a connection");
                let folder = runtime
                    .engine()
                    .block_on(async {
                        tokio::time::timeout(
                            Duration::from_secs(20),
                            remote.connection.resolve_folder(&remote.project.folder),
                        )
                        .await
                    })
                    .map_err(|_| anyhow::anyhow!("SSH project unavailable · connection timed out"))?
                    .map_err(|error| anyhow::anyhow!("SSH project unavailable · {error:#}"))?;
                anyhow::ensure!(
                    folder == remote.project.folder,
                    "SSH folder changed. Check its location in Project settings."
                );
            }
            let startup = if let Some(id) = &session {
                let row = runtime
                    .engine()
                    .sessions()
                    .into_iter()
                    .find(|row| &row.id == id)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "The original thread is no longer available in this project"
                        )
                    })?;
                StartupAction::Open(row.path)
            } else {
                StartupAction::None
            };
            runtime.start_background_services();
            let store = ProjectStore::new(runtime.agent_home());
            store.add(runtime.engine().cwd())?;
            let projects = store.catalog();
            let mut workspace = Workspace::load(runtime, startup, ui_thread)?;
            anyhow::ensure!(
                expected
                    .as_ref()
                    .is_none_or(|id| projects.identities.get(&workspace.root) == Some(id)
                        && workspace.identity.as_ref() == Some(id)),
                "The original project changed while opening"
            );
            if let Some(session) = session {
                anyhow::ensure!(
                    workspace.threads[workspace.selected].id == session,
                    "The selected session was replaced"
                );
                workspace.activities.companion = 1;
                workspace.layouts.show(Pane::Assistant);
            }
            Ok(Loaded::Project(Box::new(workspace), projects))
        });
    }

    fn navigate(&mut self, action: Action) {
        if self.loading.is_some() || self.detail.is_some() || self.remove_project_pending.is_some()
        {
            return;
        }
        if self.thread_action(&action) {
            return;
        }
        if let Action::ConfigureProject(path) = &action {
            let project = match path {
                Some(path) => {
                    let Some(project) = self.projects.rows.iter().find(|p| p.path == *path) else {
                        return;
                    };
                    Some(project.clone())
                }
                None => None,
            };
            let workspace = &mut self.work[self.current];
            workspace.projects.begin(project);
            workspace.layouts.show(Pane::Projects);
            let root = workspace.root.clone();
            self.navigate(Action::Open(root));
            return;
        }
        let target = match &action {
            Action::NewInProject(path, id) | Action::RemoveProject(path, id) => {
                Some((path, Some(id), None))
            }
            Action::RemoveConfigured(project) if self.projects.rows.contains(project) => Some((
                &project.path,
                self.projects.identities.get(&project.path),
                project.ssh.as_ref(),
            )),
            _ => None,
        };
        if let Some((root, expected, ssh)) = target {
            let remove = !matches!(action, Action::NewInProject(..));
            if root == &self.work[self.current].root
                || (expected.is_none() && ssh.is_none())
                || !self
                    .projects
                    .rows
                    .iter()
                    .any(|p| &p.path == root && p.ssh.as_ref() == ssh)
            {
                self.work[self.current].notice =
                    Some("Cannot change this project registration.".into());
                return;
            }
            if remove && self.thread_ops.prevents_project_removal(root) {
                self.work[self.current].notice =
                    Some("Finish pending thread operations before removing this project.".into());
                return;
            }
            if let Some(index) = self.work.iter().position(|w| &w.root == root) {
                if self.work[index].identity.as_ref() != expected
                    || !self
                        .projects
                        .matches_workspace(root, expected.map(String::as_str))
                {
                    self.work[self.current].notice =
                        Some("The original project is no longer available.".into());
                    return;
                }
                if remove
                    && (!self.work[index].can_remove_from_sidebar()
                        || self.work[index].flags_busy())
                {
                    self.work[self.current].notice = Some(
                        "Finish active work and save project drafts before removing it.".into(),
                    );
                    return;
                }
                if !remove {
                    let runtime = self.work[index].runtime.clone();
                    self.loading_thread = Some(index);
                    self.load(move || {
                        Ok(Loaded::Thread(
                            runtime.engine().new_conversation(runtime.startup_model()),
                        ))
                    });
                    return;
                }
            } else if !remove {
                self.load_project_expected(root.clone(), None, expected.cloned());
                return;
            }
            let path = root.clone();
            let pending_path = path.clone();
            let expected = expected.cloned();
            let ssh = ssh.cloned();
            let home = self.work[self.current].runtime.agent_home().clone();
            let (tx, rx) = async_channel::bounded(1);
            self.remove_project_pending = Some((pending_path, rx.into()));
            std::thread::spawn(move || {
                let store = ProjectStore::new(&home);
                let result = match (expected, ssh) {
                    (Some(id), None) => store.remove_registered_project(&path, &id),
                    (None, Some(remote)) => store.remove_registered_ssh(&path, &remote),
                    _ => Ok(false),
                }
                .and_then(|removed| {
                    anyhow::ensure!(removed, "The original project is no longer available");
                    Ok(store.catalog())
                });
                let _ = tx.send_blocking(result);
            });
            return;
        }
        let w = &self.work[self.current];
        let returning = matches!(action, Action::Back | Action::Forward);
        let mut candidate = self.history.clone();
        let available = |page: &Page| match page {
            Page::Portfolio => true,
            Page::Thread(root, id) | Page::Detail(root, id, _) => {
                if let Some(w) = self.work.iter().find(|w| w.root == *root) {
                    if !self.projects.matches_workspace(root, w.identity.as_deref()) {
                        return false;
                    }
                    id.is_empty()
                        || w.threads.iter().any(|t| t.id == *id)
                        || w.saved.iter().any(|t| t.id == *id)
                } else {
                    self.projects
                        .rows
                        .iter()
                        .any(|p| p.path == *root && p.ssh.is_none())
                }
            }
        };
        let page = match action {
            Action::RenameThread(..)
            | Action::MoveThread(..)
            | Action::NewInProject(..)
            | Action::ConfigureProject(..)
            | Action::RemoveConfigured(..)
            | Action::RemoveProject(..) => return,
            Action::Back => candidate.back(available).cloned(),
            Action::Forward => candidate.forward(available).cloned(),
            Action::Visit(page) => Some(page),
            Action::Review(session, request) => {
                let queue = w.runtime.engine().mutation_queue();
                if queue.session(&request).as_ref() != Some(&session)
                    || queue.find(&request).is_none()
                {
                    self.work[self.current].notice =
                        Some("This approval is no longer pending.".into());
                    return;
                }
                self.activity.review(&w.root, &session, request);
                Some(Page::Thread(w.root.clone(), session))
            }
            Action::Open(path) => {
                if let Some(other) = self.work.iter().find(|other| other.root == path) {
                    Some(Page::Thread(path, other.threads[other.selected].id.clone()))
                } else {
                    self.load_project(path, None);
                    return;
                }
            }
            Action::ShowChat => {
                let workspace = &mut self.work[self.current];
                workspace.activities.companion = 1;
                workspace.layouts.show(Pane::Assistant);
                return;
            }
            Action::New => {
                let runtime = w.runtime.clone();
                self.load(move || {
                    Ok(Loaded::Thread(
                        runtime.engine().new_conversation(runtime.startup_model()),
                    ))
                });
                return;
            }
        };
        let Some(mut page) = page else {
            self.history = candidate;
            return;
        };
        if !returning {
            candidate.visit(page.clone());
        }
        if let Page::Thread(root, id) | Page::Detail(root, id, _) = &page {
            let Some(index) = self.work.iter().position(|w| w.root == *root) else {
                if self
                    .projects
                    .rows
                    .iter()
                    .any(|p| p.path == *root && p.ssh.is_none())
                {
                    self.pending_history = Some(candidate);
                    self.load_project(root.clone(), (!id.is_empty()).then(|| id.clone()));
                }
                return;
            };
            if !self
                .projects
                .matches_workspace(root, self.work[index].identity.as_deref())
            {
                self.work[self.current].notice = Some("This folder now belongs to another project. Keep the existing draft open and reopen the replacement in a new window.".into());
                return;
            }
            let w = &mut self.work[index];
            let selected = if id.is_empty() {
                Some(w.selected)
            } else {
                w.threads.iter().position(|thread| thread.id == *id)
            };
            if let Some(i) = selected {
                if let Page::Detail(_, _, Detail::Artifact(path) | Detail::Focus(path)) = &page {
                    w.files.revisit(path);
                    self.detail = Some(PendingDetail {
                        workspace: index,
                        history: candidate,
                        conversation: None,
                    });
                    self.finish_detail();
                    return;
                }
                if w.selected != i {
                    w.select(i);
                }
                if returning
                    && matches!(page, Page::Thread(..))
                    && w.files.selected_path().is_some()
                {
                    w.files.request_focus(true);
                }
                self.current = index;
                if id.is_empty() {
                    page.bind_thread(w);
                }
            } else if let Some(row) = w.saved.iter().find(|row| row.id == *id) {
                let path = row.path.clone();
                let engine = w.runtime.engine().clone();
                self.loading_thread = Some(index);
                self.pending_history = Some(candidate);
                let id = id.clone();
                self.load(move || {
                    let thread = engine.open_conversation(&path)?;
                    anyhow::ensure!(
                        thread.session_id() == id,
                        "The selected session was replaced"
                    );
                    Ok(Loaded::Thread(thread))
                });
                return;
            } else {
                return;
            }
        }
        candidate.replace(page);
        self.history = candidate;
        self.save_history();
        self.restore_thread_draft(self.current);
    }
    // An unopened artifact can fail after the workspace itself loaded.
    // Keep the old page and both stacks until the file worker confirms it.
    fn finish_detail(&mut self) {
        let Some(mut pending) = self.detail.take() else {
            return;
        };
        let Page::Detail(_, id, Detail::Artifact(path) | Detail::Focus(path)) =
            pending.history.current()
        else {
            return;
        };
        let w = &mut self.work[pending.workspace];
        if !self
            .projects
            .matches_workspace(&w.root, w.identity.as_deref())
        {
            self.work[self.current].notice =
                Some("The original project is no longer available".into());
            return;
        }
        if w.files.revisiting(path) {
            self.detail = Some(pending);
            return;
        }
        if w.files.selected_path().as_ref() != Some(path) {
            let message = format!("Cannot reopen {} · {}", path.display(), w.files.status());
            self.work[self.current].notice = Some(message);
            self.history.remove(pending.history.current());
        } else {
            if let Some(thread) = pending.conversation {
                w.open(thread);
            } else if let Some(index) = w.threads.iter().position(|t| t.id == *id)
                && w.selected != index
            {
                w.select(index);
            }
            w.files.leave_focus();
            let mut page = pending.history.current().clone();
            page.bind_thread(w);
            pending.history.replace(page);
            self.history = pending.history;
            self.current = pending.workspace;
        }
        self.save_history();
    }
    fn save_history(&self) {
        if let (Some(trail), Some(tx)) = (&self.trail, &self.writer) {
            trail.save(&self.history, &self.work, tx);
        }
    }
    pub fn worker_waker(&self, proxy: &bevy::winit::EventLoopProxyWrapper) -> std::task::Waker {
        crate::wake::worker(
            &self.work[self.current].runtime.engine().runtime_handle(),
            proxy,
        )
    }
    fn update_catalog(&mut self, list: Catalog) {
        let paths = |catalog: &Catalog| {
            catalog
                .rows
                .iter()
                .map(|p| (p.path.clone(), p.ssh.is_some()))
                .collect::<std::collections::HashSet<_>>()
        };
        if self.projects.identities != list.identities || paths(&self.projects) != paths(&list) {
            self.thread_catalog.clear();
            self.thread_catalog_pending = None;
            self.thread_catalog_due = std::time::Instant::now();
        }
        if let Some(trail) = &mut self.trail {
            trail.prune_replaced(&list, &mut self.history);
            if let Some(history) = &mut self.pending_history {
                trail.prune_replaced(&list, history);
            }
            if let Some(detail) = &mut self.detail {
                trail.prune_replaced(&list, &mut detail.history);
            }
            trail.refresh(&list);
        }
        for w in &mut self.work {
            w.projects.sync_catalog(&list);
            if list.matches_workspace(&w.root, w.identity.as_deref())
                && let Some(project) = list.rows.iter().find(|p| p.path == w.root)
            {
                w.name.clone_from(&project.name);
            }
        }
        self.projects = list;
    }

    fn poll(&mut self, wake: &std::task::Waker, stream_wake: &std::task::Waker) {
        if let Some((_, rx)) = &mut self.remove_project_pending {
            let result = match rx.poll(wake) {
                Ok(result) => Some(result),
                Err(async_channel::TryRecvError::Closed) => {
                    Some(Err(anyhow::anyhow!("Project removal worker stopped")))
                }
                Err(async_channel::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let (path, _) = self.remove_project_pending.take().expect("pending removal");
                match result {
                    Ok(catalog) => {
                        self.activity.removed_project(&path);
                        if let Some(index) = self.work.iter().position(|w| w.root == path) {
                            let mut workspace = self.work.remove(index);
                            if index < self.current {
                                self.current -= 1;
                            }
                            if let Some(tx) = &self.writer {
                                workspace.save_layout(tx);
                                if let Some(draft) = workspace.files.checkpoint(true, false) {
                                    let _ = tx.send(Write::Draft(draft));
                                }
                            }
                            workspace.shutdown_player();
                            workspace.hide_views();
                            let runtime = workspace.runtime.clone();
                            drop(workspace);
                            std::thread::spawn(move || runtime.shutdown(Duration::from_secs(5)));
                        }
                        self.history.retain_stacks(|page| match page {
                            Page::Portfolio => true,
                            Page::Thread(root, _) | Page::Detail(root, ..) => root != &path,
                        });
                        self.update_catalog(catalog);
                        self.save_history();
                    }
                    Err(error) => {
                        self.work[self.current].notice =
                            Some(format!("Cannot remove project · {error:#}"))
                    }
                }
            }
        }
        if let Some(rx) = &self.thread_catalog_pending {
            match rx.try_recv() {
                Ok(rows) => {
                    self.thread_catalog = rows;
                    self.thread_catalog_pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.thread_catalog_pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.work[self.current].runtime.options().no_session {
            self.thread_catalog.clear();
        }
        if !self.work[self.current].runtime.options().no_session
            && matches!(self.history.current(), Page::Thread(..))
            && (self.work[self.current].threads_visible() || self.detached.shows(&Pane::Threads))
            && self.thread_catalog_pending.is_none()
            && std::time::Instant::now() >= self.thread_catalog_due
        {
            self.thread_catalog_due = std::time::Instant::now() + Duration::from_secs(5);
            let projects = self
                .projects
                .rows
                .iter()
                .filter(|p| {
                    !self.work.iter().any(|w| {
                        w.root == p.path
                            && self
                                .projects
                                .matches_workspace(&w.root, w.identity.as_deref())
                    })
                })
                .cloned()
                .collect::<Vec<_>>();
            let identities = self.projects.identities.clone();
            let home = self.work[self.current].runtime.agent_home().clone();
            let dir = self.work[self.current]
                .runtime
                .options()
                .session_dir
                .clone();
            let (tx, rx) = mpsc::channel();
            self.thread_catalog_pending = Some(rx);
            let wake = wake.clone();
            thread::spawn(move || {
                let store = ProjectStore::new(&home);
                let mut groups = std::collections::HashMap::new();
                let current_identities = store.identity_paths();
                for p in projects.into_iter().filter(|p| p.ssh.is_none()) {
                    let identity = match identities.get(&p.path) {
                        Some(id) if current_identities.get(id) == Some(&p.path) => Some(id.clone()),
                        Some(_) => None,
                        None => store.registered_project_identity(&p.path).ok().flatten(),
                    };
                    let Some(identity) = identity else { continue };
                    let rows = qt_core::projects::project_sessions(&home, &p.path, dir.as_deref());
                    let ids = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
                    let Ok(flags) = store.project_thread_flags(&identity, &ids) else {
                        continue;
                    };
                    if store
                        .registered_project_identity(&p.path)
                        .ok()
                        .flatten()
                        .as_ref()
                        != Some(&identity)
                    {
                        continue;
                    }
                    groups.insert(
                        p.path,
                        CatalogThreads {
                            identity,
                            rows,
                            flags,
                        },
                    );
                }
                let _ = tx.send(groups);
                wake.wake();
            });
        }
        if let Some(error) = self.activity.poll(&mut self.work, wake) {
            self.work[self.current].notice = Some(error);
        }
        // All workspaces in this desktop derive from its startup agent home.
        // A newly loaded workspace can have raced a settings write.
        let newest = self
            .work
            .iter()
            .map(|w| w.runtime.engine().settings_revision())
            .max()
            .unwrap_or_default();
        if let Some(source) = self
            .work
            .iter()
            .map(|w| w.runtime.engine())
            .max_by_key(|engine| engine.auth_revision())
        {
            for workspace in &self.work {
                workspace.runtime.engine().sync_stored_auth(source);
            }
        }
        let mut update = None;
        for w in &mut self.work {
            if let Some(tx) = &self.writer
                && w.runtime.engine().settings_revision() < newest
                && w.requested_settings < newest
            {
                w.requested_settings = newest;
                let _ = tx.send(Write::ReloadSettings(w.runtime.engine().clone()));
            }
            w.poll(wake, stream_wake);
            if let Some(tx) = &self.writer {
                w.flush_due_layout(tx);
            }
            if let Some(tx) = &self.writer
                && let Some(draft) = w.files.checkpoint(false, false)
            {
                let _ = tx.send(Write::Draft(draft));
            }
            if let Some(list) = w.updated.take() {
                update = Some(list);
            }
        }
        if let Some(list) = update {
            self.update_catalog(list);
        }
        if self.loading.is_none()
            && self.detail.is_none()
            && self.remove_project_pending.is_none()
            && let Some(path) = self.work[self.current].projects.created.take()
            && let Some(id) = self.projects.identities.get(&path)
        {
            self.navigate(Action::NewInProject(path, id.clone()));
        }
        if std::mem::take(&mut self.work[self.current].quit) {
            self.request_close();
        }
        while let Ok(report) = self.reports.poll(wake) {
            match report {
                WriteReport::SettingsReloaded => {}
                WriteReport::Atlas(path, message) => {
                    if self.map.retry(&path) {
                        self.work[self.current].notice = Some(message);
                    }
                }
                WriteReport::Trail(message) => self.work[self.current].notice = Some(message),
                WriteReport::Recovered(path, message) => {
                    if let Some(w) = self
                        .work
                        .iter_mut()
                        .find(|w| w.layouts.file.as_ref() == Some(&path))
                        && w.notice.as_ref() == Some(&message)
                    {
                        w.notice = None;
                    }
                }
                WriteReport::Layout(path, message) => {
                    if let Some(w) = self
                        .work
                        .iter_mut()
                        .find(|w| w.layouts.file.as_ref() == Some(&path))
                    {
                        w.retry_layout(message);
                    }
                }
            }
        }
        if self.detail.is_some() {
            self.finish_detail();
            return;
        }
        if self.loading.is_none() {
            let w = &mut self.work[self.current];
            if let Some((conversation, message)) = w.threads[w.selected].chat.switch.take() {
                let seed = w.threads[w.selected].chat.seed.take();
                w.open_switched(conversation);
                if let Some(text) = seed {
                    w.threads[w.selected].chat.seed_draft(text);
                }
                w.notice = Some(message);
                self.history.visit(Page::Thread(
                    w.root.clone(),
                    w.threads[w.selected].id.clone(),
                ));
                self.save_history();
            }
            return;
        }
        let Some(rx) = &mut self.loading else { return };
        let result = match rx.poll(wake) {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Project loader stopped")),
        };
        self.loading = None;
        let mut pending = self.pending_history.take();
        let thread_index = self.loading_thread.take();
        let (workspace, conversation) = match result {
            Ok(Loaded::Project(w, projects)) => {
                if let (Some(history), Some(trail)) = (&mut pending, &self.trail) {
                    trail.prune_replaced(&projects, history);
                }
                self.update_catalog(projects);
                let index = self
                    .work
                    .iter()
                    .position(|open| open.root == w.root)
                    .unwrap_or_else(|| {
                        self.work.push(*w);
                        self.work.len() - 1
                    });
                (index, None)
            }
            Ok(Loaded::Thread(thread)) => (thread_index.unwrap_or(self.current), Some(thread)),
            Err(e) => {
                if let Some(history) = pending {
                    self.history.remove(history.current());
                    self.save_history();
                }
                self.work[self.current].notice = Some(format!("{e:#}"));
                return;
            }
        };
        if !self.projects.matches_workspace(
            &self.work[workspace].root,
            self.work[workspace].identity.as_deref(),
        ) {
            self.work[self.current].notice =
                Some("The original project is no longer available".into());
            return;
        }
        if let Some(history) = &pending
            && let Page::Detail(_, _, Detail::Artifact(path) | Detail::Focus(path)) =
                history.current()
        {
            self.work[workspace].files.revisit(path);
            self.detail = Some(PendingDetail {
                workspace,
                history: history.clone(),
                conversation,
            });
            self.finish_detail();
            return;
        }
        self.current = workspace;
        if let Some(thread) = conversation {
            self.work[workspace].open(thread);
        }
        self.restore_thread_draft(workspace);
        let w = &mut self.work[self.current];
        if let Some(mut history) = pending {
            let mut page = history.current().clone();
            page.bind_thread(w);
            history.replace(page);
            self.history = history;
        } else {
            self.history.visit(Page::Thread(
                w.root.clone(),
                w.threads[w.selected].id.clone(),
            ));
        }
        self.save_history();
    }
    fn header(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        ui.horizontal_centered(|ui| {
            let mint = ui.visuals().hyperlink_color;
            ui.menu_button(RichText::new(" qt ").strong().size(18.).color(mint),|ui|{
                self.bookmarks(ui,action);
                if ui.button("Model jobs…").clicked() {
                    self.model_jobs.open();
                    ui.close();
                }
                if ui.button("AI workflows…").clicked() {
                    self.workflows.open();
                    ui.close();
                }
                let w=&mut self.work[self.current];
                ui.separator();
                let engine = w.runtime.engine();
                let settings = engine.settings();
                let selected = settings.raw().get("theme").and_then(|v| v.as_str());
                let mut light = self.themes.theme.as_ref().map(themes::is_light).unwrap_or(w.layouts.light);
                if self.themes.project_override {
                    ui.weak(format!("Project theme · {}", selected.unwrap_or("Desktop palette")))
                        .on_hover_text("The project settings override the global theme.");
                } else {
                    if ui.checkbox(&mut light, "Light theme").changed() {
                        w.layouts.light = light;
                        if selected.is_some() && let Some(tx) = &self.writer {
                            let _ = tx.send(Write::Theme(engine.clone(), None));
                        }
                    }
                    ui.menu_button("Theme", |ui| {
                        if ui.selectable_label(selected.is_none(), "Desktop palette").clicked() {
                            if let Some(tx) = &self.writer {
                                let _ = tx.send(Write::Theme(engine.clone(), None));
                            }
                            ui.close();
                        }
                        for name in engine.resources().themes.available_names() {
                            if ui.selectable_label(selected == Some(name.as_str()), &name).clicked() {
                                if let Some(tx) = &self.writer {
                                    let _ = tx.send(Write::Theme(engine.clone(), Some(name)));
                                }
                                ui.close();
                            }
                        }
                    });
                }
                ui.checkbox(&mut w.layouts.reduced_motion,"Reduce motion");
                ui.add_enabled(!w.layouts.reduced_motion,egui::Checkbox::new(&mut w.layouts.blink_caret,"Blink text cursor"));
                w.layouts.activity_shortcut.menu(ui);
                ui.separator();
                if !w.runtime.engine().is_ssh_project() && ui.button(if w.activities.is_novel(){"Writing tools…"}else{"Workspace packages…"}).clicked(){
                    w.manage=true; ui.close();
                }
                if ui.button("Project settings and SSH").clicked() {
                    w.layouts.show(Pane::Projects);
                    *action=Some(Action::Open(w.root.clone()));
                    ui.close();
                }
            }).response.on_hover_text("Workspace settings and bookmarks");
            for (back, label, can) in [
                (true, "‹", self.history.can_back()),
                (false, "›", self.history.can_forward()),
            ] {
                if ui
                    .add_enabled(
                        can,
                        egui::Button::new(RichText::new(label).size(21.))
                            .frame(false)
                            .min_size(egui::vec2(24., 28.)),
                    )
                    .on_hover_text(if back {
                        "Back   Alt+Left"
                    } else {
                        "Forward   Alt+Right"
                    })
                    .clicked()
                {
                    *action = Some(if back { Action::Back } else { Action::Forward });
                }
            }
            let width = ui.max_rect().width();
            let w = &mut self.work[self.current];
            let current=self.history.current();
            let name=if current==&Page::Portfolio { "All projects".into() } else { w.name.chars().take(if width<700. {14} else {28}).collect::<String>() };
            let marked=current!=&Page::Portfolio && w.indicators.attention();
            let suffix=if marked{" • ▾"}else{"  ▾"};
            ui.menu_button(RichText::new(format!("{name}{suffix}")).strong(),|ui|{
                if current!=&Page::Portfolio && w.indicators.menu(ui) {
                    w.layouts.show(Pane::Memory);
                }
                for (label,page) in [
                    ("All projects    F6",Page::Portfolio),
                    ("Overview",Page::Detail(w.root.clone(),w.threads[w.selected].id.clone(),Detail::Overview)),
                    ("Structure",Page::Detail(w.root.clone(),w.threads[w.selected].id.clone(),Detail::Structure)),
                    ("Workspace    F7",Page::Thread(w.root.clone(),w.threads[w.selected].id.clone())),
                ] {
                    if ui.selectable_label(&page==current,label).clicked(){
                        *action=Some(Action::Visit(page)); ui.close();
                    }
                }
                ui.separator();
                if ui.button("New project…").clicked() {
                    *action = Some(Action::ConfigureProject(None));
                    ui.close();
                }
                if ui.button("Open folder…    Ctrl+O").clicked() {
                    self.folder = Some(String::new());
                    ui.close();
                }
                ui.separator();
                for p in &self.projects.rows {
                    if ui
                        .selectable_label(p.path == w.root, &p.name)
                        .on_hover_text(p.path.display().to_string())
                        .clicked()
                    {
                        *action = Some(Action::Open(p.path.clone()));
                        ui.close();
                    }
                }
            });
            if self.loading.is_some() { ui.spinner(); }
            let mut search = false;
            let trailing=if width>800. {380.} else {220.};
            let space=(ui.available_width()-trailing).max(0.);
            if space>48. && current!=&Page::Portfolio {
                let crumb = match current {
                    Page::Detail(_,_,Detail::Overview) => "Overview".to_string(),
                    Page::Detail(_,_,Detail::Structure) => "Structure".to_string(),
                    Page::Detail(_,_,Detail::Activity) => "Activity".to_string(),
                    _ => w.twine_location().unwrap_or_else(||w.activities.breadcrumb(&w.files)),
                };
                ui.weak("/");
                ui.allocate_ui(egui::vec2(space,24.),|ui|{
                    if ui.add(egui::Label::new(egui::RichText::new(&crumb).weak()).truncate().sense(egui::Sense::click())).on_hover_text(format!("{crumb} · Open structure")).clicked(){
                        *action=Some(Action::Visit(Page::Detail(w.root.clone(),w.threads[w.selected].id.clone(),Detail::Structure)));
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                let title = if w.layouts.selected_custom.as_deref()==Some(Layouts::COMBINED) {
                    "Combined"
                } else if let Some(id)=&w.layouts.selected_custom {
                    w.workbench.registration.layouts.iter().find(|l| &l.id==id).map_or("Unavailable",|l|l.title.as_str())
                } else {w.layouts.selected.label()};
                ui.menu_button(format!("{}  ▾",title.chars().take(20).collect::<String>()),|ui|{
                  ui.menu_button("Show panel", |ui| {
                    for pane in Pane::ALL {
                        let shortcut = match pane {
                            Pane::Explorer => "Ctrl/Cmd+1",
                            Pane::Editor => "Ctrl/Cmd+2",
                            Pane::GRAPH => "Ctrl/Cmd+Shift+G",
                            _ => "",
                        };
                        if ui
                            .add(egui::Button::new(pane.title()).shortcut_text(shortcut))
                            .clicked()
                        {
                            w.layouts
                                .show_panel(pane, &w.workbench.registration.surfaces);
                            *action = Some(Action::Open(w.root.clone()));
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.menu_button("View instances", |ui| {
                        if w.layouts.view_menu(ui) {
                            *action = Some(Action::Open(w.root.clone()));
                        }
                    });
                    if !w.runtime.engine().is_ssh_project() {
                        if let Some(view) = w.workbench.registration.surfaces.iter().find(|s| s.kind == qt_runtime::qt_extensions::workbench::script::SurfaceKind::Outline)
                            && ui.button(&view.title).on_hover_text(&view.id).clicked() {
                            w.files.open_outline();
                            w.layouts.show_outline(&w.workbench.registration.surfaces);
                            *action = Some(Action::Open(w.root.clone()));
                            ui.close();
                        }
                        if let Some(memory) = w.workbench.registration.surfaces.iter().find(|s| s.kind == qt_runtime::qt_extensions::workbench::script::SurfaceKind::StoryMemory)
                            && ui.button(&memory.title).on_hover_text(&memory.id).clicked() {
                            w.files.check_story_context();
                            w.layouts.show_story_memory(&w.workbench.registration.surfaces);
                            *action = Some(Action::Open(w.root.clone()));
                            ui.close();
                        }
                        for (pane, title, id) in Pane::contributions(&w.workbench.registration) {
                            if ui.button(title).on_hover_text(id).clicked() {
                                w.layouts.show(pane);
                                *action = Some(Action::Open(w.root.clone()));
                                ui.close();
                            }
                        }
                    }
                  });
                  if ui.button("Reset layout").clicked(){w.layouts.reset();ui.close();}
                  ui.separator();
                    let mut presets=Preset::ALL;
                    let preferred=&w.activities.current().layouts;
                    presets.sort_by_key(|p|!preferred.iter().any(|name|name==&format!("{p:?}")));
                    for preset in presets {
                        if ui
                            .selectable_label(
                                w.layouts.selected_custom.is_none() && w.layouts.selected == preset,
                                preset.label(),
                            )
                            .clicked()
                        {
                            w.layouts.select_preset(preset);
                            *action = Some(Action::Open(w.root.clone()));
                            ui.close();
                        }
                    }
                    if !w.runtime.engine().is_ssh_project()
                        && ui
                            .selectable_label(
                                w.layouts.selected_custom.as_deref() == Some(Layouts::COMBINED),
                                "Combined",
                            )
                            .clicked()
                    {
                        w.layouts
                            .combine(&w.workbench.registration);
                        *action = Some(Action::Open(w.root.clone()));
                        ui.close();
                    }
                    for layout in &w.workbench.registration.layouts {
                        if ui
                            .selectable_label(
                                w.layouts.selected_custom.as_ref() == Some(&layout.id),
                                &layout.title,
                            )
                            .on_hover_text(&layout.id)
                            .clicked()
                        {
                            w.layouts
                                .apply_custom(layout, &w.workbench.registration.surfaces);
                            *action = Some(Action::Open(w.root.clone()));
                            ui.close();
                        }
                    }
                });
                search = ui.add(egui::Button::new(if width >= 800. {"Search or command      Ctrl K"} else {"Ctrl K"})
                    .fill(ui.visuals().extreme_bg_color).stroke(ui.visuals().window_stroke)
                    .min_size(egui::vec2(0.,29.))).clicked();
            });
            if search { self.toggle_palette(ui.ctx()); ui.ctx().request_repaint(); }
        });
    }
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        viewport: &mut crate::viewport::Viewport,
        wake: &std::task::Waker,
        interactive: bool,
    ) {
        if self.startup_recovery.is_some() {
            let loaded = self
                .startup_recovery
                .as_mut()
                .and_then(|r| r.loading.as_mut())
                .and_then(|rx| match rx.poll(wake) {
                    Ok(result) => Some(result),
                    Err(async_channel::TryRecvError::Empty) => None,
                    Err(_) => Some(Err(anyhow::anyhow!("Session loader stopped"))),
                });
            if let Some(result) = loaded
                && let Some(recovery) = &mut self.startup_recovery
            {
                recovery.loading = None;
                match result {
                    Ok(mut workspace) => {
                        if let Some(prompt) = recovery.initial.take() {
                            workspace.initial(prompt);
                        }
                        self.history = History::new(Page::Thread(
                            workspace.root.clone(),
                            workspace.threads[0].id.clone(),
                        ));
                        self.work[self.current] = workspace;
                        self.startup_recovery = None;
                        return;
                    }
                    Err(error) => {
                        recovery.error = Some(format!("Could not open session: {error:#}"))
                    }
                }
            }
            let mut proceed = false;
            let mut cancel = false;
            if let Some(recovery) = &self.startup_recovery {
                egui::Modal::new("startup-cwd".into()).show(ctx, |ui| {
                    ui.heading("Session cwd not found");
                    ui.label(recovery.issue.prompt_text());
                    if let Some(error) = &recovery.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    ui.horizontal(|ui| {
                        proceed = ui
                            .add_enabled(recovery.loading.is_none(), egui::Button::new("Continue"))
                            .clicked();
                        cancel = ui.button("Cancel").clicked();
                        if recovery.loading.is_some() {
                            ui.spinner();
                        }
                    });
                });
            }
            if cancel {
                self.startup_recovery = None;
                self.exit = true;
            } else if proceed
                && let Some(recovery) = &mut self.startup_recovery
                && recovery.loading.is_none()
            {
                let runtime = self.work[self.current].runtime.clone();
                let action = StartupAction::OpenIn(recovery.issue.session_file.clone());
                let ui_thread = std::thread::current().id();
                let (tx, rx) = async_channel::bounded(1);
                recovery.loading = Some(rx.into());
                recovery.error = None;
                thread::spawn(move || {
                    let _ = tx.send_blocking(Workspace::load(runtime, action, ui_thread));
                });
            }
            return;
        }
        if let Some((fonts, zoom)) = self.fonts.take() {
            ctx.set_zoom_factor(zoom);
            ctx.set_fonts(fonts);
        }
        if self.thread_operations_ui(ctx, wake) {
            return;
        }
        // Drain every conversation in order on each input frame. While typing,
        // let a bounded timer pick up the tail instead of queuing render work
        // for each fragment. Polling again replaces the channel listener's
        // waker, including when the editor goes quiet or the window blurs.
        let stream_wake = if interactive
            && self.work[self.current].files.editing_recently()
            && ctx.input(|i| i.focused)
        {
            std::task::Waker::noop()
        } else {
            wake
        };
        self.poll(wake, stream_wake);
        let workspace = &self.work[self.current];
        self.model_jobs
            .draw(ctx, &workspace.runtime, &workspace.root);
        self.workflows
            .draw(ctx, workspace.runtime.engine(), viewport);
        if self.loading.is_none() && self.detail.is_none() {
            self.map
                .finish_bookmark(&mut self.work[self.current], self.history.current());
            self.activity
                .focus_destination(&mut self.work[self.current], self.history.current());
        }
        if !self.work[self.current].services.needs_input() {
            self.work[self.current].services.extension_shortcuts(ctx);
        }
        // Read before egui widgets consume shortcuts and smooth scrolling.
        let layout_input = ctx.input(|i| {
            i.smooth_scroll_delta() != egui::Vec2::ZERO
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
        });
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let workflow_paths: Vec<_> = dropped.iter().map(|file| file.path()).collect();
        let workflow_handled = !workflow_paths.is_empty()
            && self.workflows.receive_files(
                ctx,
                self.work[self.current].runtime.engine(),
                &workflow_paths,
            );
        for path in workflow_paths {
            if workflow_handled || self.model_jobs.receive_file(path.to_path_buf()) {
                continue;
            }
            let w = &mut self.work[self.current];
            w.threads[w.selected].chat.attach_file(path.to_path_buf());
            w.layouts.show(Pane::Assistant);
        }
        let mut action = None;
        let mut save_target = None;
        if !self.confirm && self.folder.is_none() && !self.work[self.current].services.needs_input()
        {
            let workspace = !egui::Popup::is_any_open(ctx)
                && ctx.memory(|m| m.top_modal_layer().is_none())
                && self.history.current() != &Page::Portfolio;
            let opening = if !self.palette.is_open()
                && let Some((key, after)) = palette::Palette::take_shortcut(ctx, workspace)
            {
                self.toggle_palette(ctx);
                if key != Key::K {
                    self.palette.project_search(key == Key::O);
                }
                self.palette.defer_search(after);
                true
            } else {
                false
            };
            if !self.palette.is_open() && workspace {
                self.workspace_keys(ctx, &mut action);
            }
            if self.palette.is_open() {
                if !opening {
                    self.palette_ui(ctx, &mut action);
                }
            } else {
                if action.is_none() {
                    action = self.semantic_step(ctx);
                }
                if matches!(self.history.current(), Page::Detail(_, _, Detail::Focus(_)))
                    && !egui::Popup::is_any_open(ctx)
                    && ctx.memory(|m| m.top_modal_layer().is_none())
                    && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                {
                    action = Some(Action::Back);
                }
                if action.is_none()
                    && matches!(self.history.current(), Page::Thread(..))
                    && self.work[self.current].layouts.in_focus()
                    && !egui::Popup::is_any_open(ctx)
                    && ctx.memory(|m| m.top_modal_layer().is_none())
                    && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                {
                    let w = &mut self.work[self.current];
                    w.layouts.leave_focus();
                    w.schedule_layout();
                    w.files.request_focus(true);
                    ctx.request_repaint();
                }
                ctx.input_mut(|i| {
                    for (level, key) in [Key::F6, Key::F7, Key::F8, Key::F9, Key::F10]
                        .into_iter()
                        .enumerate()
                    {
                        if i.consume_key(Modifiers::NONE, key)
                            && let Some(page) = Page::at(level, &self.work[self.current])
                        {
                            action = Some(Action::Visit(page));
                        }
                    }
                    if i.consume_key(Modifiers::COMMAND, Key::S) {
                        // The editor still has to apply this frame's input. Bind
                        // Save now so a tab switch cannot redirect the write.
                        save_target = self.work[self.current]
                            .files
                            .selected_path()
                            .map(|path| (self.current, path));
                    }
                    if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G) {
                        let w = &mut self.work[self.current];
                        w.focus_graph();
                        action = Some(Action::Open(w.root.clone()));
                    }
                    for (key, pane) in [(Key::Num1, Pane::Explorer), (Key::Num2, Pane::Editor)] {
                        if i.consume_key(Modifiers::COMMAND, key) {
                            let w = &mut self.work[self.current];
                            w.files.request_focus(pane == Pane::Editor);
                            w.layouts
                                .show_panel(pane, &w.workbench.registration.surfaces);
                            action = Some(Action::Open(w.root.clone()));
                        }
                    }
                    if i.consume_key(Modifiers::COMMAND, Key::O) {
                        self.folder = Some(String::new());
                    }
                    if i.consume_key(Modifiers::COMMAND, Key::N) {
                        action = Some(Action::New);
                    }
                    if i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
                        action = Some(Action::Back);
                    }
                    if i.consume_key(Modifiers::ALT, Key::ArrowRight) {
                        action = Some(Action::Forward);
                    }
                });
            }
        }
        // Keyboard navigation is known before layout. Draw the destination
        // now instead of waiting for another reactive window tick.
        if let Some(navigation @ (Action::Back | Action::Forward | Action::Visit(_))) = action {
            #[cfg(target_os = "linux")]
            let activation =
                crate::phase_trace::navigation_start().map(|start| (self.current, start));
            self.navigate(navigation);
            #[cfg(target_os = "linux")]
            if let Some((previous, start)) = activation
                && self.current != previous
            {
                crate::phase_trace::project_activated(start);
            }
            ctx.request_repaint();
            action = None;
        }
        ctx.data_mut(|d| d.remove::<egui::Rect>(egui::Id::new("reading-bounds")));
        self.check_detached();
        let light = self.work[self.current].layouts.light;
        let reduced = self.work[self.current].layouts.reduced_motion;
        let blink = self.work[self.current].layouts.blink_caret && !reduced;
        let prose = self.work[self.current].activities.is_prose()
            && !matches!(self.history.current(), Page::Portfolio);
        let current = &self.work[self.current];
        self.themes
            .update(ctx, &current.root, current.runtime.engine());
        let revision = self.themes.revision;
        if self.theme != Some((light, reduced, blink, prose, revision)) {
            theme(
                ctx,
                light,
                reduced,
                blink,
                prose,
                self.themes.theme.as_ref(),
            );
            self.theme = Some((light, reduced, blink, prose, revision));
        }
        let mut root = egui::Ui::new(
            ctx.clone(),
            "viewport".into(),
            egui::UiBuilder::new()
                .layer_id(egui::LayerId::background())
                .max_rect(ctx.viewport_rect()),
        );
        let projection = self.activity.projection(&self.work, &self.projects.rows);
        let reveal = !prose
            || reduced
            || self.palette.is_open()
            || ctx.input(|i| {
                i.pointer.delta() != egui::Vec2::ZERO
                    || i.pointer.any_pressed()
                    || i.modifiers.command
                    || i.modifiers.alt
                    || i.key_pressed(egui::Key::Escape)
            });
        let quiet = ctx.data_mut(|d| {
            let quiet = d.get_temp_mut_or_default::<bool>("quiet-writing".into());
            if reveal {
                *quiet = false;
            }
            *quiet
        });
        let opacity = 1. - 0.62 * ctx.animate_bool("writing-fade".into(), quiet);
        ctx.data_mut(|d| d.insert_temp("chrome-opacity".into(), opacity));
        let activity_key = self.work[self.current].layouts.activity_shortcut.key();
        if !self.confirm
            && self.folder.is_none()
            && !self.work[self.current].services.needs_input()
            && !self.palette.is_open()
            && ctx.memory(|m| m.top_modal_layer().is_none())
        {
            self.activity.shortcuts(ctx, &projection, activity_key);
        }
        egui::Panel::top("header")
            .exact_size(46.)
            .frame(
                egui::Frame::new()
                    .fill(ctx.global_style().visuals.window_fill)
                    .inner_margin(egui::Margin::symmetric(13, 5)),
            )
            .show(&mut root, |ui| {
                ui.multiply_opacity(opacity);
                self.header(ui, &mut action)
            });
        egui::Panel::bottom("status")
            .exact_size(32.)
            .show(&mut root, |ui| {
                ui.horizontal_centered(|ui| {
                    if projection.attention().next().is_none() {
                        ui.multiply_opacity(opacity);
                    }
                    let uploads = self
                        .work
                        .iter()
                        .flat_map(|w| {
                            w.publisher_activity()
                                .map(move |a| format!("{} · {a}", w.name))
                        })
                        .collect::<Vec<_>>();
                    self.activity
                        .bar_projection(ui, &projection, activity_key, &uploads);
                    if ui
                        .selectable_label(self.map.inspector, "Inspector")
                        .clicked()
                    {
                        self.map.inspector = !self.map.inspector;
                    }
                    if self.history.current() != &Page::Portfolio
                        && self.work[self.current]
                            .runtime
                            .subagents()
                            .budget()
                            .snapshot()
                            .limit
                            == Some(0)
                        && ui
                            .button("Subagents on hold")
                            .on_hover_text("Manage new launches in Inspector")
                            .clicked()
                    {
                        self.map.inspector = true;
                    }
                    ui.separator();
                    let w = &mut self.work[self.current];
                    if self.history.current() != &Page::Portfolio {
                        let idle = !w.busy()
                            && w.threads[w.selected].chat.can_prepare_command()
                            && !self.confirm
                            && self.folder.is_none()
                            && !self.palette.is_open()
                            && ui.ctx().memory(|m| m.top_modal_layer().is_none())
                            && !egui::Popup::is_any_open(ui.ctx())
                            && !w.services.needs_input();
                        w.indicators.poll(&w.runtime, idle, wake);
                        w.services.extension_status(ui);
                    }
                    if self.history.current() != &Page::Portfolio {
                        w.threads[w.selected].chat.model_button(ui);
                        self.credits.show(ui, w, wake);
                    } else {
                        self.credits = Default::default();
                    }
                    if let Some(notice) = &w.notice {
                        if ui.button(notice).on_hover_text("Dismiss").clicked() {
                            w.notice = None;
                        }
                    } else {
                        let mut status = w.files.status();
                        if self.history.current() != &Page::Portfolio
                            && let Some(branch) = w.indicators.branch()
                        {
                            status.push_str(&format!("  ·  {branch}"));
                        }
                        ui.add(egui::Label::new(RichText::new(&status).weak()).truncate())
                            .on_hover_text(status);
                    }
                });
            });
        if self.map.inspector {
            egui::Panel::right("workspace-inspector")
                .resizable(true)
                .default_size(260.)
                .size_range(190.0..=420.0)
                .show(&mut root, |ui| self.inspector(ui, &projection, &mut action));
        }
        if self.work.iter().any(Workspace::needs_polling) {
            viewport.request_rate(30);
        }
        egui::CentralPanel::default()
            .frame(if matches!(self.history.current(), Page::Thread(..)) {
                egui::Frame::NONE.fill(ctx.global_style().visuals.extreme_bg_color)
            } else {
                egui::Frame::central_panel(root.style()).inner_margin(16.)
            })
            .show(&mut root, |ui| {
                for (index, w) in self.work.iter_mut().enumerate() {
                    if index != self.current || !matches!(self.history.current(), Page::Thread(..))
                    {
                        w.hide_views();
                    }
                }
                if !matches!(self.history.current(), Page::Portfolio) {
                    self.map.graphs.clear();
                }
                let group_search = self.work[self.current].sidebar_search().to_owned();
                let groups = if matches!(self.history.current(), Page::Thread(..))
                    && (self.work[self.current].threads_visible()
                        || self.detached.shows(&Pane::Threads))
                {
                    self.projects
                        .rows
                        .iter()
                        .filter(|p| p.path != self.work[self.current].root)
                        .map(|p| {
                            let loaded = self.work.iter().find(|w| {
                                w.root == p.path
                                    && self
                                        .projects
                                        .matches_workspace(&w.root, w.identity.as_deref())
                            });
                            let rows = loaded
                                .map(|w| w.sidebar_rows(&group_search))
                                .unwrap_or_else(|| {
                                    self.thread_catalog
                                        .get(&p.path)
                                        .map(|entry| {
                                            entry
                                                .rows
                                                .iter()
                                                .filter_map(|row| {
                                                    if !group_search.is_empty()
                                                        && !row
                                                            .title
                                                            .to_lowercase()
                                                            .contains(&group_search.to_lowercase())
                                                        && !crate::sessions::session_matches(
                                                            row,
                                                            &group_search,
                                                        )
                                                    {
                                                        return None;
                                                    }
                                                    let flags = entry
                                                        .flags
                                                        .get(&row.id)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    Some(project::ThreadRow {
                                                        id: row.id.clone(),
                                                        title: row.title.clone(),
                                                        pinned: flags.pinned,
                                                        archived: flags.archived,
                                                    })
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default()
                                });
                            let activity =
                                loaded.map(Workspace::sidebar_activity).unwrap_or_default();
                            let running = activity.keys().cloned().collect();
                            let unread = loaded
                                .map(|w| {
                                    w.threads
                                        .iter()
                                        .filter(|t| t.unread)
                                        .map(|t| t.id.clone())
                                        .collect()
                                })
                                .unwrap_or_default();
                            project::ThreadGroup {
                                root: p.path.clone(),
                                identity: loaded.and_then(|w| w.identity.clone()).or_else(|| {
                                    self.thread_catalog
                                        .get(&p.path)
                                        .map(|entry| entry.identity.clone())
                                }),
                                local: p.ssh.is_none(),
                                can_remove: loaded.is_none_or(Workspace::can_remove_from_sidebar)
                                    && !self.thread_ops.prevents_project_removal(&p.path),
                                name: p.name.clone(),
                                rows,
                                running,
                                unread,
                                activity,
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                match self.history.current() {
                    Page::Portfolio => self.portfolio(ui, &mut action, &projection, viewport),
                    Page::Thread(..) => self.work[self.current].draw(
                        ui,
                        &mut action,
                        viewport,
                        activity::navigator::Compass {
                            projects: &self.projects.rows,
                            projection: &projection,
                            activity: &mut self.activity,
                        },
                        groups,
                        &mut self.detached,
                    ),
                    Page::Detail(_, _, detail) => {
                        let w = &mut self.work[self.current];
                        ui.add_space(8.);
                        match detail {
                            Detail::Overview | Detail::Structure => {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(&w.activities.current().title);
                                    ui.weak(&w.activities.current().overview);
                                    if matches!(detail, Detail::Overview)
                                        && w.activities.destination_button(
                                            ui,
                                            &w.workbench.registration,
                                            |a| a.overview_view.as_deref(),
                                        )
                                    {
                                        action = Some(Action::Open(w.root.clone()));
                                    }
                                    if ui.button("Open activity").clicked() {
                                        w.activities.open();
                                        action = Some(Action::Open(w.root.clone()));
                                    }
                                });
                                if w.files.overview(
                                    ui,
                                    w.activities.is_novel(),
                                    matches!(detail, Detail::Structure),
                                ) {
                                    w.layouts.show(Pane::Editor);
                                    action = Some(Action::Open(w.root.clone()));
                                }
                            }
                            Detail::Activity => {
                                let t = &mut w.threads[w.selected];
                                t.unread = false;
                                ui.push_id(&t.id, |ui| t.chat.ui(ui, None, false, false));
                            }
                            Detail::Artifact(path) | Detail::Focus(path) => {
                                if w.files.selected_path().as_ref() != Some(path) {
                                    ui.label(w.files.status());
                                    if ui.button("Return to project").clicked() {
                                        action = Some(Action::Open(w.root.clone()));
                                    }
                                } else if matches!(detail, Detail::Focus(_)) {
                                    w.files.focus(ui, w.activities.is_prose());
                                } else {
                                    w.files.editor(ui, w.activities.is_prose());
                                    if let Some(next) = w.files.selected_path() {
                                        if &next != path {
                                            action = Page::at(3, w).map(Action::Visit);
                                        }
                                    } else {
                                        action = Some(Action::Open(w.root.clone()));
                                    }
                                }
                            }
                        }
                    }
                }
            });
        if let Some((workspace, path)) = save_target {
            self.work[workspace].files.save_document(&path);
        }
        if let Some(excluded) = self.work[self.current].files.find_another_file.take() {
            if !self.palette.is_open() {
                self.toggle_palette(ctx);
            }
            self.palette.project_search(false);
            self.palette.excluded_file = Some(excluded);
            ctx.request_repaint();
        }
        // Give document Find, formatting and local overlays first refusal.
        if action.is_none()
            && !self.confirm
            && self.folder.is_none()
            && !self.palette.is_open()
            && !self.work[self.current].services.needs_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && matches!(self.history.current(), Page::Thread(..))
        {
            self.remaining_keys(ctx);
        }
        self.activity
            .overlays(ctx, &mut self.work, &mut action, &projection, activity_key);
        self.work[self.current].services.overlays(ctx);
        let current = &mut self.work[self.current];
        current.manage |= std::mem::take(&mut current.files.manage_packages);
        current.packages(ctx);
        current.files.story_window(
            ctx,
            current.threads[current.selected].chat.conversation(),
            &current.runtime,
        );
        current
            .files
            .writer_window(ctx, current.threads[current.selected].chat.conversation());
        if let Some(path) = &mut self.folder {
            let mut close = false;
            egui::Modal::new("folder".into()).show(ctx, |ui| {
                ui.heading("Open project folder");
                let field = ui.add(
                    egui::TextEdit::singleline(path)
                        .desired_width(460.)
                        .hint_text("Directory path"),
                );
                if field.gained_focus() || ui.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
                ui.horizontal_wrapped(|ui| {
                    if let Some(folder) = self
                        .folder_picker
                        .button(ui, crate::projects::picker::Kind::Folder)
                        .pop()
                    {
                        *path = folder;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }
                    if !path.is_empty()
                        && (ui.button("Open").clicked() || ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        action = Some(Action::Open(PathBuf::from(path.as_str())));
                        close = true;
                    }
                });
            });
            if close {
                self.folder = None;
                self.folder_picker = Default::default();
            }
        }
        self.work[self.current].files.comparison(ctx);
        if self.confirm {
            egui::Modal::new("close".into()).show(ctx, |ui| {
                ui.heading("Close qt?");
                for w in &self.work {
                    if w.files.retained_drafts() > 0 {
                        ui.weak(format!(
                            "{} · {} inaccessible drafts will stay in recovery",
                            w.name,
                            w.files.retained_drafts()
                        ));
                    }
                    if w.files.dirty() || w.busy() {
                        ui.label(format!(
                            "{}   {}   {}",
                            w.name,
                            if w.busy() { "Running" } else { "" },
                            w.files.status()
                        ));
                    }
                }
                if self.workflows.has_unsaved() {
                    ui.label("Unsaved workflow edits");
                }
                if self.workflows.has_runs() && ui.button("Cancel workflow runs").clicked() {
                    self.workflows.cancel_runs();
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.confirm = false;
                    }
                    let save_label = if self.workflows.has_unsaved() {
                        "Save open files"
                    } else {
                        "Save all"
                    };
                    if self.work.iter().any(|w| w.files.dirty()) && ui.button(save_label).clicked()
                    {
                        for w in &mut self.work {
                            w.files.save_all();
                        }
                        self.confirm = false;
                    }
                    if ui
                        .add_enabled(
                            !self.work.iter().any(|w| w.files.saving()) && !self.workflows.busy(),
                            egui::Button::new("Stop and discard open edits"),
                        )
                        .clicked()
                    {
                        self.discard = true;
                        self.exit = true;
                    }
                });
            });
        }
        if let Some(tx) = &self.writer {
            self.map.flush(tx, ctx.input(|i| i.pointer.any_released()));
            let workspace = &mut self.work[self.current];
            if ctx.input(|i| i.pointer.any_released()) {
                workspace.save_layout(tx);
                // A new floating window has its final constrained geometry
                // only after egui has laid it out on the following frames.
                if workspace.layouts.tree().surfaces_count() > 1 {
                    workspace.schedule_layout();
                    ctx.request_repaint_after(Duration::from_millis(260));
                }
            } else if layout_input {
                workspace.schedule_layout();
            }
        }
        if let Some(action) = action {
            self.navigate(action);
            ctx.request_repaint();
        }
        for graphs in self.map.graphs.values_mut() {
            graphs.listen(wake);
        }
        // A newly created channel has no listener until its first poll.
        if self
            .loading
            .as_ref()
            .is_some_and(crate::wake::Inbox::needs_first_poll)
            || self
                .remove_project_pending
                .as_ref()
                .is_some_and(|(_, rx)| rx.needs_first_poll())
            || self.work.iter().any(Workspace::needs_first_poll)
        {
            wake.wake_by_ref();
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        self.save_history();
        if let Some(tx) = self.writer.take() {
            self.map.flush(&tx, true);
            for w in &mut self.work {
                w.save_layout(&tx);
                if let Some(draft) = w.files.checkpoint(true, self.discard && w.files.dirty()) {
                    let _ = tx.send(Write::Draft(draft));
                }
                for t in &w.threads {
                    t.chat.conversation().abort();
                }
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        for w in &mut self.work {
            w.shutdown_player();
            w.runtime.shutdown(Duration::from_secs(5));
        }
    }
}
fn theme(
    ctx: &egui::Context,
    light: bool,
    reduced: bool,
    blink: bool,
    prose: bool,
    custom: Option<&qt_core::resources::Theme>,
) {
    let rgb = Color32::from_rgb;
    let visual_light = custom.map(themes::is_light).unwrap_or(light);
    let mut v = if visual_light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let (
        mut canvas,
        mut panel,
        mut elevated,
        mut border,
        mut accent,
        mut text,
        mut secondary,
        mut editor,
        mut selected,
        mut hover,
    ) = if prose && visual_light {
        (
            rgb(239, 236, 229),
            rgb(248, 246, 240),
            rgb(252, 250, 246),
            rgb(231, 228, 218),
            rgb(39, 106, 86),
            rgb(55, 50, 43),
            rgb(108, 99, 88),
            rgb(255, 253, 247),
            rgb(211, 234, 219),
            rgb(237, 233, 223),
        )
    } else if prose {
        (
            rgb(28, 27, 26),
            rgb(37, 36, 34),
            rgb(48, 46, 43),
            rgb(57, 54, 50),
            rgb(167, 216, 190),
            rgb(236, 230, 217),
            rgb(181, 172, 158),
            rgb(46, 44, 41),
            rgb(56, 79, 68),
            rgb(62, 59, 54),
        )
    } else if visual_light {
        (
            rgb(234, 236, 239),
            rgb(245, 246, 248),
            Color32::WHITE,
            rgb(215, 220, 225),
            rgb(27, 111, 92),
            rgb(37, 50, 59),
            rgb(86, 101, 112),
            rgb(255, 254, 250),
            rgb(205, 234, 225),
            rgb(225, 239, 236),
        )
    } else {
        (
            rgb(21, 25, 30),
            rgb(28, 34, 40),
            rgb(37, 45, 53),
            rgb(54, 64, 73),
            rgb(156, 222, 203),
            rgb(225, 232, 235),
            rgb(155, 169, 183),
            rgb(24, 29, 35),
            rgb(43, 67, 63),
            rgb(45, 56, 65),
        )
    };
    if let Some(custom) = custom {
        use qt_core::resources::ThemeToken as T;
        let token = |t| themes::color(custom, t);
        let page = themes::export_color(custom.export.page_bg);
        let card = themes::export_color(custom.export.card_bg).or(page);
        canvas = page.unwrap_or(canvas);
        panel = card.unwrap_or(panel);
        elevated = token(T::ToolPendingBg).or(card).unwrap_or(elevated);
        editor = token(T::MdCodeBlock).or(page).unwrap_or(editor);
        border = token(T::BorderMuted).unwrap_or(border);
        accent = token(T::Accent).unwrap_or(accent);
        text = token(T::Text).unwrap_or(text);
        secondary = token(T::Muted)
            .or_else(|| token(T::Dim))
            .unwrap_or(secondary);
        selected = token(T::SelectedBg).unwrap_or(selected);
        hover = token(T::UserMessageBg).unwrap_or(hover);
    }
    // egui's default error red is below 4.5:1 on both desktop backgrounds.
    if visual_light {
        v.warn_fg_color = rgb(161, 58, 0);
        v.error_fg_color = rgb(176, 0, 32);
    } else {
        v.error_fg_color = rgb(255, 104, 104);
    }
    v.window_fill = panel;
    v.panel_fill = panel;
    v.extreme_bg_color = canvas;
    v.faint_bg_color = editor;
    v.hyperlink_color = custom
        .and_then(|t| themes::color(t, qt_core::resources::ThemeToken::MdLink))
        .unwrap_or(accent);
    v.selection.bg_fill = selected;
    v.selection.stroke.color = accent;
    v.window_stroke = egui::Stroke::new(1., border);
    v.weak_text_color = Some(secondary);
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    for (widget, fill, fg) in [
        (&mut v.widgets.noninteractive, panel, text),
        (&mut v.widgets.inactive, elevated, text),
        (&mut v.widgets.hovered, hover, text),
        (&mut v.widgets.active, selected, accent),
        (&mut v.widgets.open, selected, accent),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.fg_stroke.color = fg;
        widget.corner_radius = egui::CornerRadius::same(5);
    }
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1., border);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1., secondary);
    v.widgets.active.bg_stroke = egui::Stroke::new(1., accent);
    // bevy_egui 0.43 turns even delayed requests from the blinking caret
    // into immediate redraws, keeping a focused but idle editor rendering.
    v.text_cursor.blink = blink;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.animation_time = if reduced { 0. } else { 0.2 };
        s.scroll_animation = if reduced {
            egui::style::ScrollAnimation::none()
        } else {
            Default::default()
        };
        s.spacing.button_padding = egui::vec2(8., 4.);
        s.spacing.item_spacing = egui::vec2(6., if prose { 8. } else { 6. });
        for style in [
            egui::TextStyle::Body,
            egui::TextStyle::Button,
            egui::TextStyle::Monospace,
        ] {
            if let Some(font) = s.text_styles.get_mut(&style) {
                font.size = 14.;
            }
        }
    });
}

#[cfg(test)]
mod writer_tests {
    use super::*;

    #[test]
    fn desktop_save_includes_same_frame_text_and_rejects_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("drafts");
        std::fs::create_dir(&project).unwrap();
        let name = std::path::Path::new("chapter.md");
        let path = project.join(name);
        std::fs::write(&path, "Tide.\r\n").unwrap();
        let runtime = Runtime::build(qt_runtime::RuntimeOptions {
            agent_home: Some(dir.path().join("home")),
            mode: qt_runtime::RunMode::Interactive,
            ..qt_runtime::RuntimeOptions::new(&project)
        })
        .unwrap();
        let mut desktop = Desktop::new(runtime, StartupAction::None, None).unwrap();
        let ctx = egui::Context::default();
        let mut viewport = crate::viewport::Viewport::default();
        let wake = std::task::Waker::noop();
        let mut draw = |desktop: &mut Desktop, events| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1320., 880.),
                )),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| desktop.draw(ui.ctx(), &mut viewport, wake, false))
                .drop_without_applying_deltas();
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while desktop.work[0].files.selected_path().as_deref() != Some(name) {
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                desktop.work[0].files.status()
            );
            draw(&mut desktop, vec![]);
            if desktop.work[0].files.selected_path().is_none() {
                desktop.work[0].files.open_source(name.to_owned());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        desktop.work[0].files.request_focus(true);
        desktop.work[0].files.restore_atlas_selection([0, 0]);
        draw(&mut desktop, vec![]);
        draw(&mut desktop, vec![]);
        let mut save = |desktop: &mut Desktop, text: &str| {
            draw(
                desktop,
                vec![
                    egui::Event::Text(text.into()),
                    egui::Event::Key {
                        key: egui::Key::S,
                        physical_key: Some(egui::Key::S),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers {
                            command: true,
                            ctrl: !cfg!(target_os = "macos"),
                            mac_cmd: cfg!(target_os = "macos"),
                            ..Default::default()
                        },
                    },
                ],
            );
            // Assert dispatch before any later poll could trigger autosave.
            // The desktop checkpoint writer owns the actual guarded write.
            assert!(
                desktop.work[0].files.saving(),
                "{}",
                desktop.work[0].files.status()
            );
            while desktop.work[0].files.saving() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{}",
                    desktop.work[0].files.status()
                );
                desktop.poll(wake, wake);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        save(&mut desktop, "海 ");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "海 Tide.\r\n");
        std::fs::write(&path, "By another author.\r\n").unwrap();
        save(&mut desktop, "Café ");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "By another author.\r\n"
        );
        assert!(desktop.work[0].files.dirty());
        assert!(!project.join("novel.json").exists());
    }

    #[test]
    fn failed_publication_does_not_suppress_identical_final_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("layouts");
        std::fs::write(&parent, "temporarily inaccessible").unwrap();
        let file = parent.join("project.json");
        let data = serde_json::json!({"zoom": 1.25});
        let (tx, rx) = mpsc::channel();
        let (report, reports) = async_channel::unbounded();
        let worker = thread::spawn(move || write_workspace(rx, report));
        tx.send(Write::Layout(file.clone(), data.clone())).unwrap();
        assert!(
            matches!(reports.recv_blocking(), Ok(WriteReport::Layout(path, _)) if path == file)
        );
        std::fs::remove_file(parent).unwrap();
        tx.send(Write::Layout(file.clone(), data.clone())).unwrap();
        drop(tx);
        worker.join().unwrap();
        assert!(matches!(reports.try_recv(), Ok(WriteReport::Recovered(path, _)) if path == file));
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved, data);
    }
}
