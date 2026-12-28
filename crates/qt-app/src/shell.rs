//! Window shell: the projects sidebar (project folders with their threads,
//! plus the threads running right now) and the active project's
//! [`Workspace`].
//!
//! Every project folder gets its own [`Runtime`] (engine, tools, index,
//! MCP, memory scope, extensions) the first time one of its threads is
//! opened; its workspace then stays alive, so runs keep going while another
//! project or thread is shown.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qt_core::AgentHome;
use qt_core::projects::{self, Project, ProjectStore, ThreadFlags};
use qt_core::session::SessionSummary;
use qt_runtime::{Runtime, RuntimeOptions};

use crate::project_settings::{ProjectSettings, ProjectValues};
use crate::session_views::relative_time;
use crate::workspace::{
    NewSession, OpenLogin, OpenOllama, OpenResume, OpenSettings, ThreadDraft, ThreadRow,
    ToggleTheme, Workspace, WorkspaceEvent,
};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};

/// Threads listed under a project before "Show more".
const THREADS_SHOWN: usize = 8;

/// Every runtime the window built, for shutdown on quit.
#[derive(Clone, Default)]
pub struct Runtimes(pub Arc<Mutex<Vec<Runtime>>>);

impl Global for Runtimes {}

impl Runtimes {
    pub fn push(&self, runtime: Runtime) {
        self.0.lock().expect("runtimes lock").push(runtime);
    }

    pub fn all(&self) -> Vec<Runtime> {
        self.0.lock().expect("runtimes lock").clone()
    }

    /// Remove the runtime for `cwd` from the app-wide shutdown registry.
    /// The caller becomes responsible for shutting it down.
    pub fn take_for_cwd(&self, cwd: &Path) -> Option<Runtime> {
        let mut runtimes = self.0.lock().expect("runtimes lock");
        let index = runtimes
            .iter()
            .position(|runtime| runtime.engine().cwd() == cwd)?;
        Some(runtimes.remove(index))
    }
}

/// A sidebar menu action.
type ShellAction = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

/// What to do once a project's workspace is ready.
enum Then {
    NewThread,
    Open(PathBuf),
    Edit,
}

pub struct Shell {
    /// Options of the launch runtime; other projects reuse them with their
    /// own folder (command-line messages and session flags stay with the
    /// launch project).
    options: RuntimeOptions,
    home: AgentHome,
    store: ProjectStore,
    projects: Vec<Project>,
    workspaces: HashMap<PathBuf, Entity<Workspace>>,
    moved_drafts: HashMap<PathBuf, HashMap<PathBuf, ThreadDraft>>,
    active: PathBuf,
    /// Thread lists of projects without a workspace yet.
    listings: HashMap<PathBuf, Vec<SessionSummary>>,
    /// Projects whose runtime is being built.
    opening: HashMap<PathBuf, Then>,
    closing: HashMap<PathBuf, async_channel::Receiver<()>>,
    collapsed: HashSet<PathBuf>,
    show_all: HashSet<PathBuf>,
    /// Projects whose archived threads are listed.
    show_archived: HashSet<PathBuf>,
    /// Pinned/archived flags by session id.
    flags: BTreeMap<String, ThreadFlags>,
    sidebar_open: bool,
    sidebar_split: Entity<ResizableState>,
    /// Threads whose subagent tree is folded.
    folded: HashSet<PathBuf>,
    /// Re-renders the sidebar each second while a thread runs (elapsed
    /// times in the activity lines).
    _clock: Option<Task<()>>,
    subscriptions: HashMap<PathBuf, Subscription>,
    _tasks: Vec<Task<()>>,
}

impl Shell {
    pub fn new(
        launch: Entity<Workspace>,
        options: RuntimeOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime = launch.read(cx).runtime().clone();
        let home = runtime.agent_home().clone();
        let active = launch.read(cx).cwd().to_path_buf();
        let store = ProjectStore::new(&home);
        // The folder qt was opened in is always a project.
        let projects = match store.add(&active) {
            Ok(list) => list,
            Err(err) => {
                eprintln!("qt: projects: {err:#}");
                let mut list = store.load();
                if !list.iter().any(|p| p.path == active) {
                    list.push(Project::new(active.clone()));
                }
                list
            }
        };
        let flags = store.thread_flags();
        let mut this = Self {
            options,
            home,
            store,
            projects,
            workspaces: HashMap::new(),
            moved_drafts: HashMap::new(),
            active: active.clone(),
            listings: HashMap::new(),
            opening: HashMap::new(),
            closing: HashMap::new(),
            collapsed: HashSet::new(),
            show_all: HashSet::new(),
            show_archived: HashSet::new(),
            flags,
            sidebar_open: true,
            sidebar_split: cx.new(|_| ResizableState::default()),
            folded: HashSet::new(),
            _clock: None,
            subscriptions: HashMap::new(),
            _tasks: Vec::new(),
        };
        this.adopt(active, launch, window, cx);
        this.mark_shown(window, cx);
        this.load_listings(cx);
        let shell = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(shell) = shell.upgrade() else {
                return true;
            };
            let shell = shell.read(cx);
            if shell
                .workspaces
                .values()
                .any(|workspace| workspace.read(cx).is_saving_editor_files())
            {
                window.push_notification(
                    Notification::info("Wait for the editor to finish saving."),
                    cx,
                );
                return false;
            }
            if !shell
                .workspaces
                .values()
                .any(|workspace| workspace.read(cx).has_unsaved_editor_files())
            {
                return true;
            }
            window.open_alert_dialog(cx, |alert, _, _| {
                alert
                    .confirm()
                    .title("Discard unsaved editor changes?")
                    .description("Closing qt discards unsaved edits in every open project.")
                    .ok_text("Discard and close")
                    .cancel_text("Keep editing")
                    .on_ok(|_, window, cx| {
                        window.defer(cx, |window, _| window.remove_window());
                        true
                    })
            });
            false
        });
        this
    }

    /// Track `workspace` as the project at `path`.
    fn adopt(
        &mut self,
        path: PathBuf,
        workspace: Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.sidebar_open;
        let drafts = self.moved_drafts.remove(&path);
        workspace.update(cx, |w, cx| {
            w.set_sidebar_open(open, cx);
            if let Some(drafts) = drafts {
                w.store_thread_drafts(drafts);
            }
        });
        let subscription = cx.subscribe_in(
            &workspace,
            window,
            |this, _, event: &WorkspaceEvent, window, cx| match event {
                WorkspaceEvent::OpenNovel(folder, name) => {
                    if this.project(folder).is_some() {
                        this.activate(folder.clone(), Then::Edit, window, cx);
                    } else if let Err(err) = this.create_project(
                        ProjectValues {
                            folder: folder.clone(),
                            name: name.clone(),
                            instructions: String::new(),
                            files: vec![],
                            subagents: vec![],
                            ssh: None,
                        },
                        window,
                        cx,
                    ) {
                        window.push_notification(Notification::error(err), cx);
                    }
                }
                WorkspaceEvent::ToggleSidebar => this.toggle_sidebar(cx),
                WorkspaceEvent::ThreadsChanged => cx.notify(),
            },
        );
        self.subscriptions.insert(path.clone(), subscription);
        self.listings.remove(&path);
        self.workspaces.insert(path, workspace);
    }

    /// Read the thread lists of projects without a workspace (off the UI
    /// thread: listing parses every session file).
    fn load_listings(&mut self, cx: &mut Context<Self>) {
        let pending: Vec<PathBuf> = self
            .projects
            .iter()
            .map(|p| p.path.clone())
            .filter(|p| !self.workspaces.contains_key(p))
            .collect();
        if pending.is_empty() {
            return;
        }
        let home = self.home.clone();
        let session_dir = self.options.session_dir.clone();
        let task = cx.spawn(async move |this, cx| {
            let listed = cx
                .background_spawn(async move {
                    pending
                        .into_iter()
                        .map(|dir| {
                            let sessions =
                                projects::project_sessions(&home, &dir, session_dir.as_deref());
                            (dir, sessions)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for (dir, sessions) in listed {
                    if !this.workspaces.contains_key(&dir) {
                        this.listings.insert(dir, sessions);
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    fn active_workspace(&self) -> Option<&Entity<Workspace>> {
        self.workspaces.get(&self.active)
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        let open = self.sidebar_open;
        for workspace in self.workspaces.values() {
            workspace.update(cx, |w, cx| w.set_sidebar_open(open, cx));
        }
        cx.notify();
    }

    /// Show project `path`, building its runtime first when needed, then
    /// run `then` in it.
    fn activate(&mut self, path: PathBuf, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        self.collapsed.remove(&path);
        if let Some(workspace) = self.workspaces.get(&path).cloned() {
            self.active = path.clone();
            let title = self.project(&path).map(|project| project.name.clone());
            set_title(title.as_deref(), &path, window);
            workspace.update(cx, |w, cx| match then {
                Then::NewThread => w.new_session(&NewSession, window, cx),
                Then::Open(thread) => w.open_session(thread, window, cx),
                Then::Edit => w.open_project_editor(window, cx),
            });
            self.mark_shown(window, cx);
            cx.notify();
            return;
        }
        self.active = path.clone();
        self.mark_shown(window, cx);
        cx.notify();
        if self.opening.insert(path.clone(), then).is_some() {
            return;
        }
        let closing = self.closing.get(&path).cloned();
        let mut options = self.options.clone();
        options.cwd = path.clone();
        options.startup_migrations = false;
        let task = cx.spawn_in(window, async move |this, cx| {
            if let Some(closing) = closing {
                let _ = closing.recv().await;
            }
            let built = cx
                .background_spawn(async move { Runtime::build(options) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let then = this.opening.remove(&path);
                let Some(then) = then.filter(|_| this.project(&path).is_some()) else {
                    if let Ok(runtime) = built {
                        cx.background_spawn(async move {
                            runtime.shutdown(crate::SHUTDOWN_CAPTURE_TIMEOUT);
                        })
                        .detach();
                    }
                    return;
                };
                let runtime = match built {
                    Ok(runtime) => runtime,
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!(
                                "Could not open {}: {err:#}",
                                path.display()
                            )),
                            cx,
                        );
                        if this.active == path
                            && let Some(other) = this.workspaces.keys().next().cloned()
                        {
                            let title = this.project(&other).map(|project| project.name.clone());
                            set_title(title.as_deref(), &other, window);
                            this.active = other;
                            this.mark_shown(window, cx);
                        }
                        cx.notify();
                        return;
                    }
                };
                runtime.start_background_services();
                cx.global::<Runtimes>().push(runtime.clone());
                let workspace = cx.new(|cx| Workspace::new(runtime, window, cx));
                this.adopt(path.clone(), workspace, window, cx);
                if this.active == path {
                    this.activate(path, then, window, cx);
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// The New project dialog: folder, name, instructions and files.
    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let Some((engine, models)) = self.workspaces.get(&self.active).map(|workspace| {
            let workspace = workspace.read(cx);
            (workspace.runtime().engine().clone(), workspace.model_list())
        }) else {
            window.push_notification(
                Notification::info("The current project is still opening."),
                cx,
            );
            return;
        };
        // Relative paths name a sibling of the shown project.
        let base = self
            .active
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.active.clone());
        ProjectSettings::create(
            base,
            engine,
            models,
            move |values, window, cx| {
                let Some(this) = this.upgrade() else {
                    return Ok(());
                };
                this.update(cx, |this, cx| this.create_project(values, window, cx))
            },
            window,
            cx,
        );
    }

    fn create_project(
        &mut self,
        values: ProjectValues,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(ssh) = values.ssh {
            let target = ssh.clone();
            if self.projects.iter().any(|project| {
                project.ssh.as_ref().is_some_and(|existing| {
                    existing.config.host.eq_ignore_ascii_case(&ssh.config.host)
                        && existing.config.port == ssh.config.port
                        && existing.config.user == ssh.config.user
                        && existing.folder == ssh.folder
                })
            }) {
                return Err("This SSH folder is already a project.".into());
            }
            let list = self
                .store
                .configure_ssh(
                    ssh.config,
                    ssh.folder,
                    &values.name,
                    &values.instructions,
                    values.subagents,
                )
                .map_err(|err| format!("{err:#}"))?;
            let path = list
                .iter()
                .find(|project| {
                    project.ssh.as_ref().is_some_and(|existing| {
                        existing
                            .config
                            .host
                            .eq_ignore_ascii_case(&target.config.host)
                            && existing.config.port == target.config.port
                            && existing.config.user == target.config.user
                            && existing.folder == target.folder
                    })
                })
                .map(|project| project.path.clone())
                .ok_or_else(|| "SSH project was not saved.".to_string())?;
            self.projects = list;
            self.load_listings(cx);
            self.activate(path, Then::NewThread, window, cx);
            return Ok(());
        }
        if let Some(existing) = self.project(&values.folder) {
            return Err(format!(
                "{} is already a project ({}).",
                values.folder.display(),
                existing.name
            ));
        }
        let list = self
            .store
            .configure(
                &values.folder,
                &values.name,
                &values.instructions,
                values.files,
                values.subagents,
            )
            .map_err(|err| format!("{err:#}"))?;
        self.projects = list;
        self.load_listings(cx);
        self.activate(values.folder, Then::NewThread, window, cx);
        Ok(())
    }

    /// Take a project out of the sidebar. Its sessions stay on disk; the
    /// shown project and projects with running threads stay.
    fn remove_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.active {
            return;
        }
        if let Some(workspace) = self.workspaces.get(path)
            && workspace.read(cx).has_running_threads()
        {
            window.push_notification(Notification::info("This project has running threads."), cx);
            return;
        }
        if let Some(workspace) = self.workspaces.get(path)
            && workspace.read(cx).has_unsaved_editor_files()
        {
            window.push_notification(
                Notification::info("Finish saving or close the edited files first."),
                cx,
            );
            return;
        }
        match self.store.remove(path) {
            Ok(list) => {
                self.projects = list;
                self.listings.remove(path);
                self.subscriptions.remove(path);
                if let Some(workspace) = self.workspaces.remove(path) {
                    let runtime = workspace.read(cx).runtime().clone();
                    let conversations =
                        workspace.update(cx, |workspace, cx| workspace.prepare_for_removal(cx));
                    let removed = cx.global::<Runtimes>().take_for_cwd(path);
                    debug_assert!(removed.is_some(), "workspace runtime missing from registry");
                    let path = path.to_path_buf();
                    let (done, closing) = async_channel::bounded(1);
                    self.closing.insert(path.clone(), closing);
                    let task = cx.spawn(async move |this, cx| {
                        cx.background_spawn(async move {
                            for conversation in conversations {
                                conversation.shutdown();
                            }
                            runtime.shutdown(crate::SHUTDOWN_CAPTURE_TIMEOUT);
                            drop(done);
                        })
                        .await;
                        let _ = this.update(cx, |this, _| {
                            this.closing.remove(&path);
                        });
                    });
                    self._tasks.push(task);
                }
                cx.notify();
            }
            Err(err) => window.push_notification(Notification::error(format!("{err:#}")), cx),
        }
    }

    /// The sidebar rows of `project` with their pinned/archived flags,
    /// pinned first.
    fn threads(&self, project: &Path, cx: &App) -> Vec<ThreadRow> {
        let mut rows = match self.workspaces.get(project) {
            Some(workspace) => workspace.read(cx).thread_rows(),
            None => self
                .listings
                .get(project)
                .map(|list| list.iter().map(ThreadRow::saved).collect())
                .unwrap_or_default(),
        };
        for row in &mut rows {
            let flags = self.flags.get(&row.id).copied().unwrap_or_default();
            row.pinned = flags.pinned;
            row.archived = flags.archived;
        }
        rows.sort_by_key(|row| !row.pinned);
        rows
    }

    fn project(&self, path: &Path) -> Option<&Project> {
        self.projects.iter().find(|p| p.path == path)
    }

    /// Re-read the thread list of `project` (open or not).
    fn reload_project(&mut self, project: &Path, cx: &mut Context<Self>) {
        match self.workspaces.get(project).cloned() {
            Some(workspace) => workspace.update(cx, |w, cx| w.reload_threads(cx)),
            None => {
                self.listings.remove(project);
                self.load_listings(cx);
            }
        }
        cx.notify();
    }

    // ----- thread actions --------------------------------------------------------

    fn rename_thread(
        &mut self,
        project: PathBuf,
        path: PathBuf,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let unchanged = title.clone();
        crate::dialogs::open_rename(
            Some(title),
            move |name, window, cx| {
                if name == unchanged {
                    return;
                }
                let (project, path) = (project.clone(), path.clone());
                let _ = this.update(cx, |this, cx| {
                    let result = match this.workspaces.get(&project).cloned() {
                        Some(workspace) => {
                            workspace.update(cx, |w, cx| w.rename_thread(&path, &name, window, cx))
                        }
                        None => projects::rename_session_file(&path, &name),
                    };
                    match result {
                        Ok(()) => this.reload_project(&project, cx),
                        Err(err) => window.push_notification(
                            Notification::error(format!("Could not rename: {err:#}")),
                            cx,
                        ),
                    }
                });
            },
            window,
            cx,
        );
    }

    fn set_flags(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut ThreadFlags),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.store.update_thread(id, change) {
            Ok(()) => {
                self.flags = self.store.thread_flags();
                cx.notify();
                true
            }
            Err(err) => {
                window.push_notification(Notification::error(format!("{err:#}")), cx);
                false
            }
        }
    }

    fn toggle_pin(&mut self, row: &ThreadRow, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = !row.pinned;
        self.set_flags(&row.id, |f| f.pinned = pinned, window, cx);
    }

    /// Archive (hide from the list) or restore a thread. An archived thread
    /// that is shown is replaced by a new thread; a running one keeps
    /// running and stays in "Active".
    fn toggle_archive(
        &mut self,
        project: &Path,
        row: &ThreadRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let archived = !row.archived;
        let saved = self.set_flags(
            &row.id,
            |f| {
                f.archived = archived;
                if archived {
                    f.pinned = false;
                }
            },
            window,
            cx,
        );
        if saved
            && archived
            && let Some(workspace) = self.workspaces.get(project).cloned()
            && !workspace.read(cx).is_thread_running(&row.path)
        {
            workspace.update(cx, |w, cx| w.close_thread(&row.path, window, cx));
        }
    }

    /// Move a thread to another project folder (its session's working
    /// directory changes; it runs there from its next message).
    fn move_thread(
        &mut self,
        from: PathBuf,
        to: PathBuf,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(workspace) = self.workspaces.get(&from)
            && workspace.read(cx).is_thread_running(&path)
        {
            window.push_notification(
                Notification::info("Stop the thread before moving it to another project."),
                cx,
            );
            return;
        }
        let session_dir = self.options.session_dir.clone();
        match projects::move_session(&self.home, &path, &to, session_dir.as_deref()) {
            Ok(moved) => {
                let draft = self.workspaces.get(&from).cloned().and_then(|workspace| {
                    workspace.update(cx, |w, cx| {
                        w.close_thread(&path, window, cx);
                        w.take_thread_draft(&path)
                    })
                });
                if let Some(draft) = draft {
                    if let Some(workspace) = self.workspaces.get(&to) {
                        workspace.update(cx, |w, _| {
                            w.store_thread_drafts(HashMap::from([(moved.clone(), draft)]));
                        });
                    } else {
                        self.moved_drafts
                            .entry(to.clone())
                            .or_default()
                            .insert(moved.clone(), draft);
                    }
                }
                self.reload_project(&from, cx);
                self.reload_project(&to, cx);
                let name = projects::project_name(&to);
                window.push_notification(Notification::info(format!("Moved to {name}")), cx);
                self.activate(to, Then::Open(moved), window, cx);
            }
            Err(err) => window.push_notification(
                Notification::error(format!("Could not move the thread: {err:#}")),
                cx,
            ),
        }
    }

    fn edit_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project(path).cloned() else {
            return;
        };
        let this = cx.entity().downgrade();
        let Some((engine, models)) = self.workspaces.get(&self.active).map(|workspace| {
            let workspace = workspace.read(cx);
            (workspace.runtime().engine().clone(), workspace.model_list())
        }) else {
            window.push_notification(
                Notification::info("The current project is still opening."),
                cx,
            );
            return;
        };
        ProjectSettings::edit(
            project,
            engine,
            models,
            move |values, window, cx| {
                let Some(this) = this.upgrade() else {
                    return Ok(());
                };
                this.update(cx, |this, cx| {
                    let list = if let Some(ssh) = values.ssh {
                        let changed = this
                            .project(&values.folder)
                            .and_then(|project| project.ssh.as_ref())
                            != Some(&ssh);
                        let engine = this
                            .workspaces
                            .get(&values.folder)
                            .map(|workspace| workspace.read(cx).runtime().engine().clone());
                        if changed {
                            if this.opening.contains_key(&values.folder) {
                                return Err(
                                    "Wait for the project to open before changing its SSH target."
                                        .into(),
                                );
                            }
                            if this
                                .workspaces
                                .get(&values.folder)
                                .is_some_and(|workspace| workspace.read(cx).has_running_threads())
                            {
                                return Err(
                                    "Stop running threads before changing the SSH target.".into()
                                );
                            }
                            if let Some(engine) = &engine {
                                engine
                                    .check_ssh_target_change()
                                    .map_err(|err| format!("{err:#}"))?;
                            }
                        }
                        let list = this
                            .store
                            .update_ssh(
                                &values.folder,
                                ssh.config.clone(),
                                ssh.folder.clone(),
                                &values.name,
                                &values.instructions,
                                values.subagents,
                            )
                            .map_err(|err| format!("{err:#}"))?;
                        if changed && let Some(engine) = engine {
                            engine
                                .update_ssh_project(ssh)
                                .map_err(|err| format!("{err:#}"))?;
                        }
                        list
                    } else {
                        this.store
                            .configure(
                                &values.folder,
                                &values.name,
                                &values.instructions,
                                values.files,
                                values.subagents,
                            )
                            .map_err(|err| format!("{err:#}"))?
                    };
                    this.projects = list;
                    let name = this
                        .project(&values.folder)
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    window.push_notification(
                        Notification::info(format!(
                            "Saved {name}; instructions, files and subagents apply from the next message."
                        )),
                        cx,
                    );
                    cx.notify();
                    Ok(())
                })
            },
            window,
            cx,
        );
    }

    /// Tell each workspace whether its project is the one on screen.
    fn mark_shown(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (path, workspace) in &self.workspaces {
            let shown = *path == self.active;
            workspace.update(cx, |w, cx| w.set_shown(shown, window, cx));
        }
    }

    fn any_running(&self, cx: &App) -> bool {
        self.workspaces
            .values()
            .any(|w| w.read(cx).has_running_threads())
    }

    /// Tick once a second while any thread runs, so activity lines show
    /// the elapsed time.
    fn keep_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._clock.is_some() || !self.sidebar_open || !self.any_running(cx) {
            return;
        }
        self._clock = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let keep = this.sidebar_open && this.any_running(cx);
                        if keep {
                            cx.notify();
                        } else {
                            this._clock = None;
                        }
                        keep
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    fn with_active(
        &self,
        cx: &mut Context<Self>,
        window: &mut Window,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) {
        if let Some(workspace) = self.active_workspace().cloned() {
            workspace.update(cx, |w, cx| f(w, window, cx));
        }
    }

    // ----- rendering -------------------------------------------------------------

    fn thread_menu(&self, project: &Path, row: &ThreadRow, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let project = project.to_path_buf();
        let row = row.clone();
        let targets: Vec<(PathBuf, String)> = if self
            .project(&project)
            .is_some_and(|from| from.ssh.is_some())
        {
            Vec::new()
        } else {
            self.projects
                .iter()
                .filter(|p| p.path != project && p.ssh.is_none())
                .map(|p| (p.path.clone(), p.name.clone()))
                .collect()
        };
        let id = SharedString::from(format!("thread-menu-{}", row.path.display()));
        div()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new(id)
                    .icon(IconName::Ellipsis)
                    .ghost()
                    .xsmall()
                    .dropdown_menu(move |menu, window, cx| {
                        let item = |label: &str, f: ShellAction| {
                            let this = this.clone();
                            PopupMenuItem::new(label.to_string()).on_click(move |_, window, cx| {
                                // After the menu closes and restores focus, so
                                // a dialog the action opens keeps it.
                                let (f, this) = (f.clone(), this.clone());
                                window.defer(cx, move |window, cx| {
                                    let _ = this.update(cx, |this, cx| f(this, window, cx));
                                });
                            })
                        };
                        let (p, r) = (project.clone(), row.clone());
                        let mut menu = menu.item(item(
                            "Rename…",
                            Rc::new(move |this, window, cx| {
                                this.rename_thread(
                                    p.clone(),
                                    r.path.clone(),
                                    r.title.clone(),
                                    window,
                                    cx,
                                )
                            }),
                        ));
                        let r = row.clone();
                        menu = menu.item(item(
                            if row.pinned { "Unpin" } else { "Pin" },
                            Rc::new(move |this, window, cx| this.toggle_pin(&r, window, cx)),
                        ));
                        let (p, r) = (project.clone(), row.clone());
                        menu = menu.item(item(
                            if row.archived { "Unarchive" } else { "Archive" },
                            Rc::new(move |this, window, cx| {
                                this.toggle_archive(&p, &r, window, cx)
                            }),
                        ));
                        if !targets.is_empty() {
                            let this = this.clone();
                            let (from, path, targets) =
                                (project.clone(), row.path.clone(), targets.clone());
                            menu = menu.separator().submenu(
                                "Move to project",
                                window,
                                cx,
                                move |mut sub, _, _| {
                                    for (to, name) in &targets {
                                        let this = this.clone();
                                        let (from, to, path) =
                                            (from.clone(), to.clone(), path.clone());
                                        sub = sub.item(PopupMenuItem::new(name.clone()).on_click(
                                            move |_, window, cx| {
                                                let (from, to, path) =
                                                    (from.clone(), to.clone(), path.clone());
                                                let _ = this.update(cx, |this, cx| {
                                                    this.move_thread(from, to, path, window, cx)
                                                });
                                            },
                                        ));
                                    }
                                    sub
                                },
                            );
                        }
                        menu
                    }),
            )
            .into_any_element()
    }

    /// A thread row with its running subagents as a collapsible tree.
    fn render_thread(
        &self,
        project: &Path,
        row: &ThreadRow,
        project_label: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent = self
            .render_thread_row(project, row, project_label, cx)
            .into_any_element();
        if row.children.is_empty() || self.folded.contains(&row.path) {
            return parent.into_any_element();
        }
        let theme = cx.theme().clone();
        let mut tree = v_flex().child(parent);
        let last = row.children.len() - 1;
        for (i, child) in row.children.iter().enumerate() {
            let id = SharedString::from(format!(
                "child-{}-{}-{}",
                project_label.is_some(),
                row.path.display(),
                child.key
            ));
            let tip = if child.detail.is_empty() {
                format!("{} — {}", child.name, child.status)
            } else {
                format!("{} — {}\n{}", child.name, child.status, child.detail)
            };
            let (mark, color) = match child.status.as_str() {
                "completed" => ("✓", theme.success),
                "failed" | "interrupted" => ("✕", theme.danger),
                _ => ("•", theme.muted_foreground),
            };
            tree = tree.child(
                h_flex()
                    .id(id)
                    .pl(px(30.))
                    .pr_2()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.border)
                            .child(if i == last { "└" } else { "├" }),
                    )
                    .child(if child.running {
                        Spinner::new().xsmall().into_any_element()
                    } else {
                        div()
                            .flex_none()
                            .text_color(color)
                            .child(mark)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(110.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(child.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(theme.muted_foreground)
                            .child(if child.detail.is_empty() {
                                child.status.clone()
                            } else {
                                child.detail.clone()
                            }),
                    ),
            );
        }
        tree.into_any_element()
    }

    fn render_thread_row(
        &self,
        project: &Path,
        row: &ThreadRow,
        project_label: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = row.current && project == self.active;
        let has_children = !row.children.is_empty();
        let folded = self.folded.contains(&row.path);
        let fold_path = row.path.clone();
        let id = SharedString::from(format!(
            "thread-{}-{}",
            project_label.is_some(),
            row.path.display()
        ));
        let open_project = project.to_path_buf();
        let path = row.path.clone();
        let meta = match (project_label, row.modified) {
            (Some(name), _) => name.to_string(),
            (None, Some(time)) => relative_time(time),
            (None, None) => "now".to_string(),
        };
        let menu = self.thread_menu(project, row, cx);
        let status: Option<(String, Hsla)> = if row.needs_input {
            Some(("Waiting for your input".into(), theme.warning))
        } else {
            // The count stands in for the tree while it is folded.
            let running = row.children.iter().filter(|c| c.running).count();
            let agents = match running {
                0 => None,
                1 => Some("1 subagent".to_string()),
                n => Some(format!("{n} subagents")),
            }
            .filter(|_| folded || row.activity.is_none());
            match (row.activity.clone(), agents) {
                (Some(text), Some(agents)) => {
                    Some((format!("{text} · {agents}"), theme.muted_foreground))
                }
                (Some(text), None) => Some((text, theme.muted_foreground)),
                (None, Some(agents)) => Some((format!("{agents} running"), theme.muted_foreground)),
                (None, None) => None,
            }
        };
        h_flex()
            .id(id)
            .when(!has_children, |el| el.pl_6())
            .when(has_children, |el| el.pl_1())
            .pr_1()
            .py_0p5()
            .gap_1p5()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .when(current, |el| {
                el.bg(theme.sidebar_accent)
                    .text_color(theme.sidebar_accent_foreground)
            })
            .when(!current, |el| {
                el.hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
            })
            .when(row.archived, |el| el.opacity(0.7))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate(open_project.clone(), Then::Open(path.clone()), window, cx)
            }))
            .when(has_children, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!(
                            "fold-{}-{}",
                            project_label.is_some(),
                            row.path.display()
                        )))
                        .flex_none()
                        .w(px(16.))
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.folded.remove(&fold_path) {
                                this.folded.insert(fold_path.clone());
                            }
                            cx.notify();
                        }))
                        .child(
                            Icon::new(if folded {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .xsmall()
                            .text_color(theme.muted_foreground),
                        ),
                )
            })
            .when(row.pinned, |el| {
                el.child(
                    Icon::new(IconName::StarFill)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(row.unread || row.needs_input, |el| {
                                el.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(row.title.clone()),
                    )
                    .when_some(status, |el, (text, color)| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(color)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(text),
                        )
                    }),
            )
            .map(|el| {
                if row.needs_input {
                    el.child(
                        div()
                            .id(SharedString::from(format!("needs-{}", row.path.display())))
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(
                                    "Waiting for your input — open the thread",
                                )
                                .build(window, cx)
                            })
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .xsmall()
                                    .text_color(theme.warning),
                            ),
                    )
                } else if row.running {
                    el.child(Spinner::new().xsmall())
                } else if row.unread {
                    el.child(div().size_2().rounded_full().bg(theme.primary))
                } else {
                    el
                }
            })
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(meta),
            )
            .child(menu)
    }

    fn project_menu(&self, project: &Project, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let path = project.path.clone();
        let removable = path != self.active;
        let key = path.display().to_string();
        div()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new(SharedString::from(format!("project-menu-{key}")))
                    .icon(IconName::Ellipsis)
                    .ghost()
                    .xsmall()
                    .dropdown_menu(move |menu: PopupMenu, _, _| {
                        let (edit, new, remove, editor) =
                            (this.clone(), this.clone(), this.clone(), this.clone());
                        let (p1, p2, p3, p4) =
                            (path.clone(), path.clone(), path.clone(), path.clone());
                        menu.item(PopupMenuItem::new("Project settings…").on_click(
                            move |_, window, cx| {
                                let (p, edit) = (p1.clone(), edit.clone());
                                window.defer(cx, move |window, cx| {
                                    let _ = edit
                                        .update(cx, |this, cx| this.edit_project(&p, window, cx));
                                });
                            },
                        ))
                        .item(
                            PopupMenuItem::new("New thread").on_click(move |_, window, cx| {
                                let p = p2.clone();
                                let _ = new.update(cx, |this, cx| {
                                    this.activate(p, Then::NewThread, window, cx)
                                });
                            }),
                        )
                        .item(
                            PopupMenuItem::new("Open Editor").on_click(move |_, window, cx| {
                                let path = p4.clone();
                                let _ = editor.update(cx, |this, cx| {
                                    this.activate(path, Then::Edit, window, cx);
                                });
                            }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Remove from sidebar")
                                .disabled(!removable)
                                .on_click(move |_, window, cx| {
                                    let p = p3.clone();
                                    let _ = remove
                                        .update(cx, |this, cx| this.remove_project(&p, window, cx));
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_project(&self, project: &Project, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let path = project.path.clone();
        let collapsed = self.collapsed.contains(&path);
        let active = path == self.active;
        let opening = self.opening.contains_key(&path);
        let all = self.threads(&path, cx);
        let running = all.iter().filter(|t| t.running).count();
        let waiting = all.iter().filter(|t| t.needs_input).count();
        let (archived, threads): (Vec<ThreadRow>, Vec<ThreadRow>) =
            all.into_iter().partition(|t| t.archived && !t.running);
        let key = path.display().to_string();
        let show_all = self.show_all.contains(&path);
        let shown = if show_all {
            threads.len()
        } else {
            threads.len().min(THREADS_SHOWN)
        };
        let has_context = !project.instructions.trim().is_empty() || !project.files.is_empty();

        let mut col = v_flex().gap_0p5();
        let toggle_path = path.clone();
        let new_path = path.clone();
        let settings_path = path.clone();
        let menu = self.project_menu(project, cx);
        col = col.child(
            h_flex()
                .id(SharedString::from(format!("project-{key}")))
                .px_2()
                .py_1()
                .gap_1p5()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(theme.sidebar_accent.opacity(0.4)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.collapsed.remove(&toggle_path) {
                        this.collapsed.insert(toggle_path.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .xsmall()
                    .text_color(theme.muted_foreground),
                )
                .child(
                    Icon::new(if active {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    })
                    .small(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .child(project.name.clone()),
                )
                .when(has_context, |el| {
                    el.child(
                        Icon::new(IconName::FileText)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    )
                })
                .when(opening, |el| el.child(Spinner::new().xsmall()))
                .when(!opening && collapsed && waiting > 0, |el| {
                    el.child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(theme.warning),
                    )
                })
                .when(!opening && collapsed && running > 0, |el| {
                    el.child(Spinner::new().xsmall())
                })
                .when(running > 0, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{running} running")),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new(SharedString::from(format!("settings-{key}")))
                                .icon(IconName::Settings)
                                .ghost()
                                .xsmall()
                                .tooltip("Project settings: name, instructions, files, subagents")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_project(&settings_path, window, cx)
                                })),
                        ),
                )
                .child(menu)
                .child(
                    div()
                        .flex_none()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new(SharedString::from(format!("new-{key}")))
                                .icon(IconName::Plus)
                                .ghost()
                                .xsmall()
                                .tooltip("New thread in this project")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.activate(new_path.clone(), Then::NewThread, window, cx)
                                })),
                        ),
                ),
        );
        if collapsed {
            return col;
        }
        if threads.is_empty() {
            col = col.child(
                div()
                    .pl_6()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if opening {
                        "Opening…"
                    } else {
                        "No threads yet"
                    }),
            );
        }
        for row in threads.iter().take(shown) {
            col = col.child(self.render_thread(&path, row, None, cx));
        }
        let link = |id: String, label: String| {
            div()
                .id(SharedString::from(id))
                .pl_6()
                .py_0p5()
                .text_xs()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(label)
        };
        if threads.len() > THREADS_SHOWN {
            let more_path = path.clone();
            col = col.child(
                link(
                    format!("more-{key}"),
                    if show_all {
                        "Show less".to_string()
                    } else {
                        format!("Show all ({})", threads.len())
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.show_all.remove(&more_path) {
                        this.show_all.insert(more_path.clone());
                    }
                    cx.notify();
                })),
            );
        }
        if !archived.is_empty() {
            let open = self.show_archived.contains(&path);
            let archived_path = path.clone();
            col = col.child(
                link(
                    format!("archived-{key}"),
                    format!(
                        "{} Archived ({})",
                        if open { "▾" } else { "▸" },
                        archived.len()
                    ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.show_archived.remove(&archived_path) {
                        this.show_archived.insert(archived_path.clone());
                    }
                    cx.notify();
                })),
            );
            if open {
                for row in &archived {
                    col = col.child(self.render_thread(&path, row, None, cx));
                }
            }
        }
        col
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let section = |label: &'static str| {
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .child(label)
        };

        // Threads running anywhere, across projects.
        let mut active_rows: Vec<(PathBuf, String, ThreadRow)> = Vec::new();
        for project in &self.projects {
            if self.workspaces.contains_key(&project.path) {
                for row in self.threads(&project.path, cx) {
                    if row.running || row.needs_input || row.children.iter().any(|c| c.running) {
                        active_rows.push((project.path.clone(), project.name.clone(), row));
                    }
                }
            }
        }

        let mut list = v_flex()
            .id("projects")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_0p5()
            .px_2()
            .pb_2();
        if !active_rows.is_empty() {
            list = list.child(section("Active"));
            for (project, name, row) in &active_rows {
                list = list.child(self.render_thread(project, row, Some(name), cx));
            }
        }
        list = list.child(
            h_flex()
                .items_center()
                .child(div().flex_1().child(section("Projects")))
                .child(
                    Button::new("new-project")
                        .icon(IconName::Plus)
                        .label("New project")
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(|this, _, window, cx| this.new_project(window, cx))),
                ),
        );
        for project in &self.projects {
            list = list.child(self.render_project(project, cx));
        }

        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Threads"),
                    )
                    .child(
                        Button::new("add-project")
                            .icon(IconName::FolderOpen)
                            .ghost()
                            .small()
                            .tooltip("New project")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.new_project(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("resume")
                            .icon(IconName::Search)
                            .ghost()
                            .small()
                            .tooltip("Search sessions (Ctrl/Cmd+R)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.with_active(cx, window, |w, window, cx| {
                                    w.open_resume(&OpenResume, window, cx)
                                })
                            })),
                    )
                    .child(
                        Button::new("new-session")
                            .icon(IconName::Plus)
                            .ghost()
                            .small()
                            .tooltip("New thread (Ctrl/Cmd+N)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let active = this.active.clone();
                                this.activate(active, Then::NewThread, window, cx)
                            })),
                    ),
            )
            .child(list)
            .child(self.render_footer(cx))
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        h_flex()
            .px_2()
            .py_2()
            .gap_1()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .child(
                Button::new("login")
                    .icon(IconName::User)
                    .label("Login")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_active(cx, window, |w, window, cx| {
                            w.open_login(&OpenLogin, window, cx)
                        })
                    })),
            )
            .child(
                Button::new("ollama")
                    .icon(IconName::Cpu)
                    .ghost()
                    .small()
                    .tooltip("Ollama")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_active(cx, window, |w, window, cx| {
                            w.open_ollama(&OpenOllama, window, cx)
                        })
                    })),
            )
            .child(
                Button::new("memory")
                    .icon(IconName::BookOpen)
                    .ghost()
                    .small()
                    .tooltip("Memory (/memory)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_active(cx, window, |w, window, cx| {
                            let host = w.memory_host(cx);
                            crate::memory::open_panel(
                                host,
                                crate::memory::Section::Status,
                                window,
                                cx,
                            )
                        })
                    })),
            )
            .child(
                Button::new("settings")
                    .icon(IconName::Settings)
                    .ghost()
                    .small()
                    .tooltip("Settings (Ctrl/Cmd+,)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_active(cx, window, |w, window, cx| {
                            w.open_settings(&OpenSettings, window, cx)
                        })
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("theme")
                    .icon(if theme.is_dark() {
                        IconName::Sun
                    } else {
                        IconName::Moon
                    })
                    .ghost()
                    .small()
                    .tooltip("Toggle light/dark theme")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_active(cx, window, |w, window, cx| {
                            w.toggle_theme(&ToggleTheme, window, cx)
                        })
                    })),
            )
    }
}

fn set_title(project_name: Option<&str>, path: &Path, window: &mut Window) {
    let name = project_name
        .map(str::to_owned)
        .unwrap_or_else(|| projects::project_name(path));
    window.set_window_title(&format!("qt — {name}"));
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_clock(window, cx);
        let theme = cx.theme().clone();
        let content: AnyElement = match self.active_workspace() {
            Some(workspace) => workspace.clone().into_any_element(),
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Spinner::new())
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("Opening {}…", self.active.display())),
                )
                .into_any_element(),
        };
        let sidebar = self.sidebar_open;
        div()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .map(|el| {
                if sidebar {
                    el.child(
                        h_resizable("project-sidebar-split")
                            .with_state(&self.sidebar_split)
                            .child(
                                resizable_panel()
                                    .size(px(280.))
                                    .size_range(px(200.)..px(480.))
                                    .child(self.render_sidebar(cx)),
                            )
                            .child(
                                resizable_panel().child(div().size_full().min_w_0().child(content)),
                            ),
                    )
                } else {
                    el.child(content)
                }
            })
    }
}
