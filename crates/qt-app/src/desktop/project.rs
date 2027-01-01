mod packages;
mod thread_list;
use super::*;
use crate::{chat::Chat, files::Files, services::Services};
mod activities;
mod companion;
use activities::Activities;
mod execution;
mod instagram;

#[cfg(all(feature = "publisher-loopback", debug_assertions))]
fn check_fixture_root(root: &std::path::Path) -> anyhow::Result<()> {
    let temp = std::fs::canonicalize("/tmp")?;
    let home = std::fs::canonicalize(std::env::var("QT_CODING_AGENT_DIR")?)?;
    let root = root.canonicalize()?;
    anyhow::ensure!(
        std::env::var("QT_PUBLISHER_LOOPBACK_ONLY").as_deref() == Ok("1")
            && home.starts_with(&temp)
            && home != temp
            && root.starts_with(&temp)
            && root != temp,
        "Use a disposable loopback project and agent home"
    );
    Ok(())
}

mod kinematics;
mod publisher;
mod telemetry;
mod workflow;
use crate::{manuscript::Manuscript, projects::Projects};
use egui_dock::TabViewer;
use qt_core::{AgentEvent, ContentBlock, Conversation};
use qt_runtime::qt_extensions::workbench::{
    Manager, Workbench,
    script::{Registration, Source, SurfaceKind},
};
use std::{collections::VecDeque, sync::Arc, time::Instant};

type Stream = Receiver<AgentEvent>;

pub(super) struct ThreadRow {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub archived: bool,
}

pub(super) struct ThreadGroup {
    pub root: PathBuf,
    pub identity: Option<String>,
    pub local: bool,
    pub can_remove: bool,
    pub name: String,
    pub rows: Vec<ThreadRow>,
    pub running: std::collections::HashSet<String>,
    pub unread: std::collections::HashSet<String>,
    pub activity: std::collections::HashMap<String, thread_list::Activity>,
}
pub(super) struct Thread {
    pub chat: Chat,
    pub name: String,
    pub id: String,
    pub session_path: PathBuf,
    pub dismissed: bool,
    pub unread: bool,
    startup: VecDeque<(String, Vec<ContentBlock>)>,
    runs: VecDeque<Stream>,
    was_busy: bool,
}
impl Thread {
    pub(super) fn can_transfer(&self) -> bool {
        self.startup.is_empty() && self.runs.is_empty()
    }
    fn new(
        runtime: &Runtime,
        conversation: Conversation,
        title: Option<String>,
        catalog: crate::chat::ProjectCatalog,
    ) -> Self {
        let name = title
            .or_else(|| conversation.name())
            .unwrap_or_else(|| "New thread".into());
        Self {
            id: conversation.session_id(),
            session_path: conversation.session_path(),
            name,
            chat: Chat::new(runtime.clone(), conversation, catalog),
            startup: VecDeque::new(),
            runs: VecDeque::new(),
            dismissed: false,
            unread: false,
            was_busy: false,
        }
    }
    fn poll(&mut self, wake: &std::task::Waker, stream_wake: &std::task::Waker) {
        let streaming = self.chat.receiving();
        self.chat.poll(wake, stream_wake);
        if streaming && !self.chat.receiving() {
            self.unread = true;
        }
        if !self.chat.busy()
            && self.chat.outcome() == Some(qt_core::activity::RunOutcome::Cancelled)
            && !self.startup.is_empty()
        {
            let (lines, images): (Vec<_>, Vec<_>) = self.startup.drain(..).unzip();
            self.chat
                .restore_prompt(lines.join("\n"), images.into_iter().flatten().collect());
        }
        if !self.chat.receiving() {
            if let Some(stream) = self.runs.pop_front() {
                self.chat.attach(stream);
            } else if !self.chat.busy()
                && let Some((text, images)) = self.startup.pop_front()
            {
                self.chat.enqueue_startup(text, images);
            }
        }
        let busy = self.chat.busy();
        if busy || self.was_busy {
            self.dismissed = false;
            if let Some(name) = self.chat.conversation().name() {
                self.name = name;
            } else if self.name == "New thread"
                && let Some(qt_core::message::Message::User {
                    content: qt_core::message::UserContent::Text(text),
                    ..
                }) = self.chat.conversation().messages().first()
            {
                self.name = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(72)
                    .collect();
            }
        }
        self.was_busy = busy;
    }
}

pub(super) struct Workspace {
    pub requested_settings: u64,
    pub indicators: super::indicators::Indicators,
    pub runtime: Runtime,
    pub root: PathBuf,
    pub identity: Option<String>,
    pub name: String,
    pub layouts: Layouts,
    pub workbench: Workbench,
    pub manage: bool,
    inspection: packages::State,
    candidate: packages::Candidate,
    reload: Option<crate::wake::Inbox<anyhow::Result<Workbench>>>,
    package_error: Option<String>,
    pub files: Files,
    changes: crate::files::changes::Panel,
    pub threads: Vec<Thread>,
    catalog: crate::chat::ProjectCatalog,
    pub selected: usize,
    pub saved: Vec<SessionSummary>,
    saved_by_id: std::sync::OnceLock<Vec<usize>>,
    pub services: Services,
    simulation: kinematics::Arm,
    package_arm: kinematics::Arm,
    telemetry: telemetry::Panel,
    publisher: publisher::Queue,
    sound: Option<crate::model_jobs::SoundWorkshop>,
    instagram: instagram::Queue,
    workflow: workflow::Panel,
    execution: execution::Panel,
    manuscript: Manuscript,
    views: crate::views::Views,
    pub(super) projects: Projects,
    search: String,
    thread_list: thread_list::State,
    compass_search: String,
    pub updated: Option<crate::projects::Catalog>,
    pub quit: bool,
    pub activities: Activities,
    pub notice: Option<String>,
    streams: crate::wake::Inbox<(String, Stream)>,
    layout_due: Option<Instant>,
}
impl Workspace {
    pub(super) fn flags_busy(&mut self) -> bool {
        self.thread_list.flags_busy()
    }
    pub(super) fn replace_saved(
        &mut self,
        rows: Vec<SessionSummary>,
        flags: thread_list::FlagReply,
    ) {
        self.thread_list.refresh(flags);
        self.saved = rows;
        self.saved_by_id.take();
    }
    pub(super) fn twine_location(&mut self) -> Option<String> {
        let tab = self.files.twine_tab()?;
        let tree = self.layouts.tree();
        let path = tree.find_tab(&tab)?;
        let leaf = tree[path.surface][path.node].get_leaf()?;
        (leaf.active == path.tab).then(|| self.manuscript.twine_location())
    }

    pub fn publisher_activity(&self) -> impl Iterator<Item = String> + '_ {
        self.publisher.activity().chain(self.instagram.activity())
    }

    /// Run on the launch thread before Bevy starts, or a project loader.
    pub fn load(
        runtime: Runtime,
        action: StartupAction,
        ui_thread: std::thread::ThreadId,
    ) -> anyhow::Result<Self> {
        let engine = runtime.engine();
        let root = engine.cwd().to_path_buf();
        let store = ProjectStore::new(runtime.agent_home());
        // A local registration owns its folder independently of whether
        // conversation or navigation history is being recorded.
        let identity = (!engine.is_ssh_project())
            .then(|| store.identity(&root).ok())
            .flatten();
        let name = store
            .project(&root)
            .map(|p| p.name)
            .unwrap_or_else(|| projects::project_name(&root));
        let (tx, streams) = async_channel::unbounded();
        runtime.set_session_run_sink(Some(Arc::new(move |id, events| {
            let _ = tx.try_send((id, events));
        })));
        let services = Services::new(runtime.clone(), ui_thread);
        let conversation = match &action {
            StartupAction::Open(path) => engine.open_conversation(path)?,
            StartupAction::OpenIn(path) => engine.open_conversation_in(path, engine.cwd())?,
            StartupAction::Fork(path) => engine.fork_session(path)?,
            _ => engine.new_conversation(runtime.startup_model()),
        };
        runtime.apply_startup_selection(&conversation);
        runtime.activate(&conversation);
        let saved = if runtime.options().no_session {
            vec![]
        } else {
            engine.sessions()
        };
        let title = saved
            .iter()
            .find(|s| s.id == conversation.session_id())
            .map(|s| s.title.clone());
        let catalog = crate::chat::ProjectCatalog::default();
        let threads = vec![Thread::new(&runtime, conversation, title, catalog.clone())];

        let mut files = Files::new(engine.clone(), !runtime.options().no_session);
        files.bind_navigation_index(runtime.index_service().clone());

        let (mut layouts, notice) = match Layouts::load(engine) {
            Ok(value) => (value, None),
            Err(error) => (
                Layouts::default(),
                Some(format!("Layout unavailable · {error:#}")),
            ),
        };
        let (workbench, package_error) = if engine.is_ssh_project() {
            (Workbench::default(), None)
        } else {
            match Manager::new(engine.home()).load(&root) {
                Ok(active) => (active, None),
                Err(error) => (Workbench::default(), Some(format!("{error:#}"))),
            }
        };
        if !runtime.options().no_session && !engine.is_ssh_project() {
            files.restore_recent(&layouts.recently_closed);
        }
        files.bind_tools(&workbench);
        layouts.bind_writing(&workbench.registration);
        let mut activities = Activities::new(&workbench.registration, &mut layouts);
        if !runtime.options().no_session && !engine.is_ssh_project() {
            activities.pin = layouts
                .document_pin
                .clone()
                .and_then(companion::ContextPin::restore);
        }
        files.restore_assistant(
            layouts
                .fiction_assistant
                .or(layouts.writing)
                .unwrap_or(false),
        );
        if action == StartupAction::Resume {
            layouts.show(Pane::Threads);
        }
        if engine.is_ssh_project() {
            layouts.show(Pane::Assistant);
        }
        Ok(Self {
            requested_settings: 0,
            indicators: super::indicators::Indicators::new(&runtime),
            views: Default::default(),
            publisher: publisher::Queue::restore(&runtime, workbench.publisher_binding()),
            sound: None,
            instagram: instagram::Queue::restore(&runtime, workbench.instagram_binding()),
            workbench,
            manage: false,
            inspection: Default::default(),
            candidate: Default::default(),
            reload: None,
            package_error,
            simulation: Default::default(),
            package_arm: Default::default(),
            telemetry: Default::default(),
            workflow: Default::default(),
            execution: Default::default(),
            manuscript: Manuscript::new(engine.clone()),
            projects: Projects::new(runtime.clone()),
            updated: None,
            quit: false,
            search: String::new(),
            thread_list: thread_list::State::load(
                &store,
                identity.as_deref(),
                &saved.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            ),
            compass_search: String::new(),
            runtime,
            root,
            identity,
            name,
            layouts,
            threads,
            catalog,
            selected: 0,
            saved,
            saved_by_id: Default::default(),
            services,
            files,
            changes: Default::default(),
            activities,
            notice,
            streams: streams.into(),
            layout_due: None,
        })
    }
    pub fn initial(&mut self, initial: InitialPrompt) {
        self.threads[0].startup = initial.into_lines().into();
        self.activities.companion = 1;
        self.layouts.show(Pane::Assistant);
    }
    pub fn poll(&mut self, wake: &std::task::Waker, stream_wake: &std::task::Waker) {
        self.files.poll(wake);
        self.views.listen(wake);
        if let Some(rx) = &mut self.reload {
            let result = match rx.poll(wake) {
                Ok(result) => Some(result),
                Err(async_channel::TryRecvError::Closed) => {
                    Some(Err(anyhow::anyhow!("package worker stopped")))
                }
                Err(_) => None,
            };
            if let Some(result) = result {
                self.reload = None;
                self.inspection = Default::default();
                self.hide_views();
                self.candidate = Default::default();
                match result {
                    Ok(active) => {
                        self.workbench = active;
                        self.package_error = None;
                    }
                    Err(error) => {
                        self.workbench = Workbench::default();
                        self.package_error = Some(format!("{error:#}"));
                    }
                }
                self.publisher =
                    publisher::Queue::restore(&self.runtime, self.workbench.publisher_binding());
                self.instagram =
                    instagram::Queue::restore(&self.runtime, self.workbench.instagram_binding());
                if !self.workbench.registration.surfaces.iter().any(|surface| {
                    surface.kind == qt_runtime::qt_extensions::workbench::script::SurfaceKind::Sound
                }) {
                    self.sound = None;
                }
                self.files.bind_tools(&self.workbench);
                self.layouts.activity = Some(self.activities.current().id.clone());
                let pin = self
                    .activities
                    .pin
                    .take()
                    .and_then(|p| companion::ContextPin::restore(p.path));
                self.activities = Activities::new(&self.workbench.registration, &mut self.layouts);
                self.activities.pin = pin;
                self.activities.resume_tab(self.files.selected_path());
                self.layouts.bind_writing(&self.workbench.registration);
            }
        }
        self.publisher.poll(wake);
        self.instagram.poll(wake);
        while let Ok((owner, events)) = self.streams.poll(wake) {
            if let Some(thread) = self.threads.iter_mut().find(|t| t.id == owner) {
                if thread.chat.receiving() {
                    thread.runs.push_back(events)
                } else {
                    thread.chat.attach(events);
                }
            }
        }
        for thread in &mut self.threads {
            thread.poll(wake, stream_wake);
            if let Some(name) = thread.chat.conversation().name() {
                thread.name = name;
            }
        }
        let chat = &mut self.threads[self.selected].chat;
        if let Some(pane) = chat.requested.take() {
            self.layouts.show(pane);
        }
        if let Some((pane, cmd)) = chat.subsystem.take() {
            self.services.command(pane, &cmd);
        }
        if std::mem::take(&mut chat.quit) {
            self.quit = true;
        }
    }
    pub fn needs_first_poll(&self) -> bool {
        self.streams.needs_first_poll()
            || self
                .reload
                .as_ref()
                .is_some_and(crate::wake::Inbox::needs_first_poll)
            || self
                .threads
                .iter()
                .any(|thread| thread.chat.needs_first_poll())
    }

    pub fn needs_polling(&self) -> bool {
        self.threads
            .iter()
            .any(|thread| !thread.chat.receiving() && thread.chat.busy())
            || {
                let agents = self.runtime.subagents();
                let slots = agents.budget().snapshot();
                (slots.limit != Some(0) || slots.used > 0) && agents.has_active_workers()
            }
    }

    pub fn busy(&self) -> bool {
        self.threads.iter().any(|t| t.chat.busy()) || self.runtime.subagents().has_active_workers()
    }
    pub fn open(&mut self, conversation: Conversation) {
        let id = conversation.session_id();
        let name = self
            .saved
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.title.clone());
        self.threads.push(Thread::new(
            &self.runtime,
            conversation,
            name,
            self.catalog.clone(),
        ));
        self.select(self.threads.len() - 1);
    }
    pub fn open_switched(&mut self, conversation: Conversation) {
        let old = &mut self.threads[self.selected];
        let startup = if std::mem::take(&mut old.chat.startup_switch) {
            std::mem::take(&mut old.startup)
        } else {
            VecDeque::new()
        };
        self.open(conversation);
        self.threads[self.selected].startup = startup;
    }
    pub fn select(&mut self, index: usize) {
        if index != self.selected
            && let Some(previous) = self.threads.get_mut(self.selected)
        {
            previous.chat.finish_accounts_frame();
        }
        self.selected = index;
        self.runtime
            .activate(self.threads[index].chat.conversation());
        self.activities.companion = 1;
        self.layouts.show(Pane::Assistant);
    }
    pub fn open_graph(&mut self, story: bool) {
        self.views.graph_story = Some(story);
        self.focus_graph();
    }
    pub fn focus_graph(&mut self) {
        self.layouts.show(Pane::GRAPH);
        self.views.focus_graph = true;
    }
    /// The saved snapshot is immutable for the lifetime of this workspace.
    /// Index positions rather than duplicating session text or changing recency order.
    pub fn saved_positions(&self, id: &str) -> &[usize] {
        let order = self.saved_by_id.get_or_init(|| {
            let mut positions: Vec<_> = (0..self.saved.len()).collect();
            positions.sort_unstable_by_key(|&i| self.saved[i].id.as_str());
            positions
        });
        let start = order.partition_point(|&i| self.saved[i].id.as_str() < id);
        let matches = order[start..].partition_point(|&i| self.saved[i].id == id);
        &order[start..start + matches]
    }

    pub fn rows(&self) -> Vec<(String, String)> {
        self.threads
            .iter()
            .rev()
            .map(|t| (t.id.as_str(), t.name.as_str()))
            .chain(
                self.saved
                    .iter()
                    .filter(|s| !self.threads.iter().any(|t| t.id == s.id))
                    .map(|s| (s.id.as_str(), s.title.as_str())),
            )
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect()
    }
    pub(super) fn can_remove_from_sidebar(&self) -> bool {
        !self.busy()
            && !self.projects.has_pending_edit()
            && !self.services.needs_input()
            && !self
                .threads
                .iter()
                .any(|t| self.services.needs_input_for(&t.id))
            && !self.files.dirty()
            && !self.files.saving()
            && self.threads.iter().all(|t| {
                t.can_transfer() && t.chat.transferable_draft() && t.chat.can_prepare_command()
            })
    }

    pub(super) fn threads_visible(&mut self) -> bool {
        self.layouts.tree().iter_all_nodes().any(|(_, node)| {
            node.get_leaf().is_some_and(|leaf| {
                !leaf.collapsed && leaf.tabs.get(leaf.active.0) == Some(&Pane::Threads)
            })
        })
    }

    pub(super) fn sidebar_activity(
        &self,
    ) -> std::collections::HashMap<String, thread_list::Activity> {
        let queue = self.runtime.engine().mutation_queue();
        let waiting: std::collections::HashSet<_> = queue
            .review_items()
            .into_iter()
            .filter_map(|(id, _)| queue.session(&id))
            .collect();
        let mut result = std::collections::HashMap::new();
        for thread in &self.threads {
            let activity = thread.chat.thread_activity();
            let workers = self.runtime.subagents().workers(&thread.id);
            let workers_running = workers.iter().any(|worker| worker.active);
            let mut children: Vec<_> = activity
                .children
                .into_iter()
                .map(|child| thread_list::Child {
                    name: child.agent,
                    status: child.status,
                    detail: child.detail,
                })
                .collect();
            children.extend(workers.iter().filter(|worker| worker.active).map(|worker| {
                thread_list::Child {
                    name: format!("{} · {}", worker.name, worker.agent),
                    status: worker.status.clone(),
                    detail: worker.task.clone(),
                }
            }));
            let needs_input =
                waiting.contains(&thread.id) || self.services.needs_input_for(&thread.id);
            if thread.chat.busy() || workers_running || needs_input {
                let status = if needs_input {
                    Some("Waiting for your input".into())
                } else {
                    activity.status.or_else(|| {
                        if thread.chat.busy() {
                            Some("Thinking".into())
                        } else {
                            Some(format!(
                                "{} subagent{} running",
                                children.len(),
                                if children.len() == 1 { "" } else { "s" }
                            ))
                        }
                    })
                };
                result.insert(
                    thread.id.clone(),
                    thread_list::Activity {
                        needs_input,
                        status,
                        since: if needs_input { None } else { activity.since },
                        children,
                    },
                );
            }
        }
        result
    }

    pub(super) fn sidebar_search(&self) -> &str {
        &self.search
    }

    pub(super) fn sidebar_rows(&self, search: &str) -> Vec<ThreadRow> {
        self.rows()
            .into_iter()
            .filter_map(|(id, title)| {
                let matches = search.is_empty()
                    || title.to_lowercase().contains(&search.to_lowercase())
                    || self
                        .saved
                        .iter()
                        .any(|s| s.id == id && crate::sessions::session_matches(s, search));
                if !matches {
                    return None;
                }
                let flags = self.thread_list.flags_for(&id);
                Some(ThreadRow {
                    id,
                    title,
                    pinned: flags.pinned,
                    archived: flags.archived,
                })
            })
            .collect()
    }
    // Bound outstanding changes even for a continuous wheel gesture. Poll
    // every project, including one hidden by a switch before its deadline.
    pub fn schedule_layout(&mut self) {
        self.layout_due
            .get_or_insert_with(|| Instant::now() + Duration::from_millis(250));
    }
    pub fn flush_due_layout(&mut self, writer: &std::sync::mpsc::Sender<Write>) {
        if self
            .layout_due
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.save_layout(writer);
        }
    }
    pub fn retry_layout(&mut self, message: String) {
        self.notice = Some(message);
        self.layout_due
            .get_or_insert_with(|| Instant::now() + Duration::from_secs(2));
    }
    pub fn save_layout(&mut self, writer: &std::sync::mpsc::Sender<Write>) {
        self.layout_due = None;
        if let Some(file) = &self.layouts.file {
            self.layouts.activity = Some(self.activities.current().id.clone());
            if !self.runtime.options().no_session && !self.runtime.engine().is_ssh_project() {
                self.layouts.recently_closed = self.files.recently_closed().to_vec();
                self.layouts.document_pin = self
                    .activities
                    .pin
                    .as_ref()
                    .map(|p| &p.path)
                    .filter(|path| trail::relative(path))
                    .cloned();
            }
            self.layouts.writing = None;
            self.layouts.fiction_assistant =
                Some(self.runtime.engine().workspace_profile().is_some());
            match self.layouts.snapshot() {
                Ok(value) => {
                    if writer.send(Write::Layout(file.clone(), value)).is_err() {
                        self.notice = Some("Layout writer stopped".into());
                    }
                }
                Err(e) => self.notice = Some(format!("Cannot save layout · {e}")),
            }
        }
    }
    pub fn shutdown_player(&mut self) {
        self.manuscript.shutdown_player();
    }
    pub fn hide_views(&mut self) {
        if let Some(thread) = self.threads.get_mut(self.selected) {
            thread.chat.finish_accounts_frame();
        }
        self.files.hide_outline();
        self.files.hide_draft_preview();
        self.manuscript.begin_frame();
        self.manuscript.finish_frame();
        self.simulation.hide();
        self.package_arm.hide();
        self.workflow = Default::default();
        self.telemetry = Default::default();
        self.views.begin();
        self.views.finish(&mut self.layouts.views);
    }

    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        action: &mut Option<Action>,
        viewport: &mut crate::viewport::Viewport,
        compass: activity::navigator::Compass,
        groups: Vec<ThreadGroup>,
        detached: &mut detached::Detached,
    ) {
        detached.owner(self);
        let rows =
            self.rows()
                .into_iter()
                .filter(|(id, title)| {
                    self.search.is_empty()
                        || title.to_lowercase().contains(&self.search.to_lowercase())
                        || self.saved.iter().any(|s| {
                            &s.id == id && crate::sessions::session_matches(s, &self.search)
                        })
                })
                .collect();
        let active = self.selected;
        let busy = self.busy();
        let mut thread_activity = std::collections::HashMap::new();
        let mut running_threads = std::collections::HashSet::new();
        let mut unread_threads = std::collections::HashSet::new();
        let show_threads = self.threads_visible() || detached.shows(&Pane::Threads);
        if show_threads {
            thread_activity = self.sidebar_activity();
            running_threads.extend(thread_activity.keys().cloned());
            unread_threads.extend(
                self.threads
                    .iter()
                    .filter(|t| t.unread)
                    .map(|t| t.id.clone()),
            );
        }
        let id = ui.id().with(&self.root);
        self.activities.sync(
            &mut self.files,
            &mut self.layouts,
            &self.workbench.registration,
        );
        let twine = self.twine_location();
        let writing_columns = self.layouts.selected_custom.is_none()
            && matches!(
                self.layouts.selected,
                Preset::Write | Preset::Plan | Preset::Explore | Preset::Timeline | Preset::Review
            );
        self.layouts.window_inset = egui::Frame::window(ui.style()).total_margin();
        let (tree, saved) = self.layouts.dock();
        self.views.begin();
        self.simulation.visible = false;
        self.package_arm.visible = false;
        self.manuscript.begin_frame();
        self.workflow.visible = false;
        self.telemetry.visible = false;
        // Follow a single active spatial view. Multiple visible graphs or
        // boards have no implicit priority over one another.
        let inspection = {
            use crate::views::Kind;
            let mut active = tree.iter_all_nodes().filter_map(|(_, node)| {
                let leaf = node.get_leaf().filter(|leaf| !leaf.collapsed)?;
                let pane = leaf.tabs.get(leaf.active.0)?;
                let registration = &self.workbench.registration;
                match pane {
                    Pane::View(kind @ (Kind::Graph | Kind::Canvas | Kind::Timeline), index)
                        if *kind == Kind::Graph
                            || registration
                                .surfaces
                                .iter()
                                .any(|v| Some(v.kind) == surface(pane)) =>
                    {
                        Some((kind.key(*index), *kind))
                    }
                    Pane::Missing(key)
                        if key.strip_prefix("plugin:").is_some_and(|id| {
                            registration.views.iter().any(|view| view.id == id)
                        }) =>
                    {
                        Some((key.clone(), Kind::Graph))
                    }
                    Pane::Missing(key) => {
                        match pane.package_surface(&registration.surfaces)?.kind {
                            SurfaceKind::Canvas => Some((key.clone(), Kind::Canvas)),
                            SurfaceKind::Timeline => Some((key.clone(), Kind::Timeline)),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            });
            active.next().filter(|_| active.next().is_none())
        };
        let mut viewer = Viewer {
            detached,
            secondary: false,
            inspection,
            twine,
            busy,
            simulation: &mut self.simulation,
            package_arm: &mut self.package_arm,
            telemetry: &mut self.telemetry,
            publisher: &mut self.publisher,
            sound: &mut self.sound,
            instagram: &mut self.instagram,
            publisher_binding: self.workbench.publisher_binding(),
            instagram_binding: self.workbench.instagram_binding(),
            workflow: &mut self.workflow,
            workflow_binding: self.workbench.workflow_binding(),
            execution: &mut self.execution,
            project_id: self.identity.as_deref(),
            binding: self.workbench.telemetry_binding(),
            registration: &self.workbench.registration,
            manage: &mut self.manage,
            views: &mut self.views,
            saved,
            viewport,
            runtime: &self.runtime,
            root: &self.root,
            project_name: &self.name,
            files: &mut self.files,
            changes: &mut self.changes,
            thread: &mut self.threads[active],
            services: &mut self.services,
            manuscript: &mut self.manuscript,
            projects: &mut self.projects,
            updated: &mut self.updated,
            search: &mut self.search,
            thread_list: &mut self.thread_list,
            show_threads,
            running_threads,
            thread_activity,
            unread_threads,
            compass,
            compass_search: &mut self.compass_search,
            rows,
            groups,
            action,
            activities: &mut self.activities,
            remote: self.runtime.engine().is_ssh_project(),
        };
        crate::layouts::responsive::show(tree, writing_columns, id, ui, &mut viewer);
        let primary = ui.ctx().clone();
        if let Some((mut root, mut pane)) = viewer.detached.begin(&primary) {
            viewer.secondary = true;
            egui::CentralPanel::default().show(&mut root, |ui| {
                let mut dock = false;
                ui.horizontal(|ui| {
                    ui.strong(pane.title());
                    dock = ui.button("Dock back").clicked();
                    dock |= viewer.detached.drag_handle(ui, &primary, tree);
                });
                ui.separator();
                if dock {
                    *viewer.detached = Default::default();
                    ui.ctx().request_repaint();
                } else {
                    viewer.ui(ui, &mut pane);
                }
            });
        }
        self.threads[active].chat.finish_accounts_frame();
        self.manuscript.finish_frame();
        if let Some(path) = self.manuscript.open_alternate.take() {
            *action = Some(Action::Open(path));
        }
        if !self.workflow.visible {
            self.workflow = Default::default();
        }
        if !self.telemetry.visible {
            self.telemetry = Default::default();
        }
        if !self.package_arm.visible {
            self.package_arm.hide();
        }
        if !self.simulation.visible {
            self.simulation.hide();
        }
        self.views.finish(saved);
        if self.files.finish_preview_frame() {
            self.layouts
                .show_draft_preview(&self.workbench.registration.surfaces);
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.files.request_twine)
            && let Some(tab) = self.files.twine_tab()
        {
            let tree = self.layouts.tree();
            if tree.find_tab(&tab).is_none()
                && let Some(editor) = tree.find_tab(&Pane::Editor)
            {
                tree[editor.surface][editor.node].insert_tab(egui_dock::TabIndex(0), tab.clone());
            }
            self.layouts.show(tab);
            ui.ctx().request_repaint();
        }
        if self.files.finish_outline_frame() {
            self.layouts
                .show_outline(&self.workbench.registration.surfaces);
            ui.ctx().request_repaint();
        }
        if self
            .files
            .take_story_dock_request(&self.workbench.registration.surfaces)
        {
            self.layouts
                .show_story_memory(&self.workbench.registration.surfaces);
            ui.ctx().request_repaint();
        }
        self.files.finish_symbol_frame(ui.ctx());
        if std::mem::take(&mut self.files.focus_editor) {
            self.layouts.show(Pane::Editor);
        }
    }
}

struct Viewer<'a> {
    detached: &'a mut detached::Detached,
    secondary: bool,
    inspection: Option<(String, crate::views::Kind)>,
    twine: Option<String>,
    busy: bool,
    simulation: &'a mut kinematics::Arm,
    package_arm: &'a mut kinematics::Arm,
    telemetry: &'a mut telemetry::Panel,
    publisher: &'a mut publisher::Queue,
    sound: &'a mut Option<crate::model_jobs::SoundWorkshop>,
    instagram: &'a mut instagram::Queue,
    publisher_binding: Option<&'a qt_runtime::qt_extensions::workbench::publisher::Binding>,
    instagram_binding: Option<&'a qt_runtime::qt_extensions::workbench::instagram::Binding>,
    workflow: &'a mut workflow::Panel,
    workflow_binding: Option<&'a qt_runtime::qt_extensions::workbench::workflow::Binding>,
    execution: &'a mut execution::Panel,
    project_id: Option<&'a str>,
    binding: Option<&'a qt_runtime::qt_extensions::workbench::telemetry::Binding>,
    registration: &'a Registration,
    manage: &'a mut bool,
    views: &'a mut crate::views::Views,
    saved: &'a crate::views::Saved,
    viewport: &'a mut crate::viewport::Viewport,
    runtime: &'a Runtime,
    root: &'a PathBuf,
    project_name: &'a str,
    files: &'a mut Files,
    changes: &'a mut crate::files::changes::Panel,
    thread: &'a mut Thread,
    services: &'a mut Services,
    manuscript: &'a mut Manuscript,
    projects: &'a mut Projects,
    updated: &'a mut Option<crate::projects::Catalog>,
    search: &'a mut String,
    thread_list: &'a mut thread_list::State,
    show_threads: bool,
    running_threads: std::collections::HashSet<String>,
    thread_activity: std::collections::HashMap<String, thread_list::Activity>,
    unread_threads: std::collections::HashSet<String>,
    compass: activity::navigator::Compass<'a>,
    compass_search: &'a mut String,
    rows: Vec<(String, String)>,
    groups: Vec<ThreadGroup>,
    action: &'a mut Option<Action>,
    activities: &'a mut Activities,
    remote: bool,
}
fn surface(tab: &Pane) -> Option<qt_runtime::qt_extensions::workbench::script::SurfaceKind> {
    use qt_runtime::qt_extensions::workbench::script::SurfaceKind;
    match tab {
        Pane::Manuscript => Some(SurfaceKind::Manuscript),
        Pane::View(crate::views::Kind::Timeline, _) => Some(SurfaceKind::Timeline),
        Pane::View(crate::views::Kind::Canvas, _) => Some(SurfaceKind::Canvas),
        _ => None,
    }
}

impl TabViewer for Viewer<'_> {
    type Tab = Pane;
    fn title(&mut self, tab: &mut Pane) -> egui::WidgetText {
        if matches!(tab, Pane::Missing(_)) && self.files.twine_tab().as_ref() == Some(tab) {
            return self.manuscript.twine_title().into();
        }
        match tab {
            Pane::Explorer => return "Navigator".into(),
            Pane::Assistant => return "Companion".into(),
            Pane::Editor if self.activities.is_novel() => {
                return if self.files.dirty() {
                    "Manuscript •"
                } else {
                    "Manuscript"
                }
                .into();
            }
            _ => {}
        }
        if let Some(view) = tab.package_surface(&self.registration.surfaces) {
            if view.kind == SurfaceKind::Manuscript && view.title == "Manuscript" {
                return Pane::Manuscript.title().to_owned().into();
            }
            return view.title.clone().into();
        }
        if let Pane::Missing(name) = tab
            && let Some(id) = name.strip_prefix("plugin:")
            && let Some(view) = self.registration.views.iter().find(|v| v.id == id)
        {
            return view.title.clone().into();
        }
        if let Pane::Missing(name) = tab
            && (name.starts_with("plugin:") || name.starts_with("surface:"))
            && let Some(label) = name.rsplit('.').next()
        {
            return format!("{label} · unavailable").into();
        }
        if let Some(kind) = surface(tab)
            && let Some(view) = self.registration.surfaces.iter().find(|s| s.kind == kind)
        {
            return match tab {
                Pane::Manuscript if view.title == "Manuscript" => tab.title().to_owned().into(),
                Pane::View(_, index) if *index > 1 => format!("{} {index}", view.title).into(),
                _ => view.title.clone().into(),
            };
        }
        if *tab == Pane::Compass {
            return "Compass".into();
        }
        if let Pane::View(kind, index) = tab
            && *index > 1
        {
            format!("{} {index}", kind.title()).into()
        } else if *tab == Pane::Editor && self.files.dirty() {
            "Editor  •".into()
        } else {
            tab.title().to_owned().into()
        }
    }
    fn id(&mut self, tab: &mut Pane) -> egui::Id {
        egui::Id::new((self.root, &*tab))
    }
    fn scroll_bars(&self, _: &Pane) -> [bool; 2] {
        [false, false]
    }
    fn on_tab_button(&mut self, tab: &mut Pane, response: &egui::Response) {
        crate::layouts::responsive::measure_tab(tab, response);
        self.detached.tab_target(tab, response);
        if response.clicked() {
            self.activities.tab_selected(tab, self.files);
            response.ctx.request_repaint();
        }
    }
    fn context_menu(&mut self, ui: &mut egui::Ui, tab: &mut Pane, _: egui_dock::NodePath) {
        self.detached.menu(ui, tab);
    }
    fn is_closeable(&self, tab: &Pane) -> bool {
        !self.detached.shows(tab)
    }
    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Pane) {
        if !self.secondary && self.detached.placeholder(ui, tab) {
            return;
        }
        if matches!(tab, Pane::Explorer | Pane::Assistant | Pane::Threads) {
            let opacity = ui
                .ctx()
                .data(|d| d.get_temp::<f32>("chrome-opacity".into()))
                .unwrap_or(1.);
            ui.multiply_opacity(opacity);
        }
        if self.remote
            && matches!(
                tab,
                Pane::Explorer
                    | Pane::Editor
                    | Pane::Manuscript
                    | Pane::View(..)
                    | Pane::Missing(_)
            )
        {
            ui.weak("Use Assistant to work with the remote project.");
            return;
        }
        if matches!(tab, Pane::Missing(_)) && self.files.twine_tab().as_ref() == Some(tab) {
            self.manuscript
                .twine_workspace(ui, self.files, self.thread.chat.conversation());
            return;
        }
        if let Some(kind) = surface(tab)
            && !self.registration.surfaces.iter().any(|s| s.kind == kind)
        {
            ui.heading(tab.title());
            ui.label("This view needs an active writing package. Your files and saved layout are unchanged.");
            if ui.button("Workspace packages…").clicked() {
                *self.manage = true;
            }
            if ui.button("Show editor").clicked() {
                self.files.focus_editor = true;
            }
            return;
        }
        if let Some(view) = tab.package_surface(&self.registration.surfaces) {
            use qt_runtime::qt_extensions::workbench::script::SurfaceKind;
            let kind = match view.kind {
                SurfaceKind::Manuscript => {
                    return self.manuscript.ui(
                        ui,
                        self.files,
                        &self.registration.actions,
                        self.thread.chat.conversation(),
                    );
                }
                SurfaceKind::DraftPreview => return self.files.preview_panel(ui),
                SurfaceKind::Outline => return self.files.outline_panel(ui),
                SurfaceKind::StoryMemory => {
                    return self.files.story_panel(
                        ui,
                        self.thread.chat.conversation(),
                        self.runtime,
                    );
                }
                SurfaceKind::Sound => {
                    return self
                        .sound
                        .get_or_insert_with(|| crate::model_jobs::SoundWorkshop::new(self.runtime))
                        .ui(ui, self.runtime, self.root);
                }
                SurfaceKind::Publisher => {
                    if self.remote {
                        ui.weak("Publisher requires a local project.");
                    } else if let Some(binding) =
                        self.publisher_binding.filter(|b| b.view() == view.id)
                    {
                        self.publisher.ui(
                            ui,
                            self.runtime,
                            binding,
                            self.files,
                            self.thread.chat.conversation(),
                        );
                    } else {
                        ui.weak("Reload project packages to use Publisher.");
                    }
                    return;
                }
                SurfaceKind::Instagram => {
                    if self.remote {
                        ui.weak("Instagram requires a local project.");
                    } else if let Some(binding) =
                        self.instagram_binding.filter(|b| b.view() == view.id)
                    {
                        self.instagram.ui(
                            ui,
                            self.runtime,
                            binding,
                            self.publisher_binding,
                            self.thread.chat.conversation(),
                        );
                    } else {
                        ui.weak("Reload project packages to use Instagram.");
                    }
                    return;
                }
                SurfaceKind::Workflow => {
                    if let Some(binding) = self.workflow_binding.filter(|b| b.view() == view.id) {
                        self.workflow.ui(ui, self.runtime, binding);
                    } else {
                        ui.weak("Reload project packages to inspect this workflow.");
                    }
                    return;
                }
                SurfaceKind::Execution => {
                    if self.runtime.options().no_session {
                        ui.weak("Session recording is off.");
                    } else if let Some(project) = self.project_id {
                        if let Some(session) = self.execution.ui(
                            ui,
                            project,
                            &self.compass.activity.timeline,
                            &self.rows,
                        ) {
                            *self.action = Some(Action::Visit(Page::Detail(
                                self.root.clone(),
                                session,
                                Detail::Activity,
                            )));
                        }
                    } else {
                        ui.weak("This project has no saved identity.");
                    }
                    return;
                }
                SurfaceKind::Telemetry => {
                    if let Some(binding) = self.binding.filter(|b| b.view() == view.id) {
                        self.telemetry.ui(ui, self.viewport, self.runtime, binding);
                    } else {
                        ui.weak("Reload project packages to use telemetry.");
                    }
                    return;
                }
                SurfaceKind::Simulation => return self.package_arm.ui(ui, self.viewport),
                SurfaceKind::Workers => {
                    let agents = self.runtime.subagents();
                    let slots = agents.budget().snapshot();
                    let workers = agents.workers(&self.thread.id);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.strong(format!(
                            "Project · {} in use · {} waiting",
                            slots.used, slots.waiting
                        ));
                        ui.separator();
                        ui.label(format!("Persistent workers · {}", self.thread.name));
                        if workers.is_empty() {
                            ui.weak("No persistent workers in this thread.");
                        }
                        for worker in workers {
                            ui.group(|ui| {
                                ui.strong(format!("{} · {}", worker.name, worker.status));
                                ui.label(worker.task);
                                if !worker.last_error.is_empty() {
                                    ui.colored_label(
                                        ui.visuals().error_fg_color,
                                        worker.last_error,
                                    );
                                }
                            });
                        }
                    });
                    return;
                }
                SurfaceKind::Mesh => crate::views::Kind::Asset,
                SurfaceKind::Reference => crate::views::Kind::Reference,
                SurfaceKind::Timeline => crate::views::Kind::Timeline,
                SurfaceKind::Canvas => crate::views::Kind::Canvas,
            };
            self.views.show_named(
                format!("surface:{}", view.id),
                kind,
                self.saved,
                self.activities.is_novel(),
                |model, _| {
                    if let crate::views::Model::Asset(preview) = model {
                        preview.ui(ui, self.files, self.runtime, self.viewport);
                    } else if let crate::views::Model::Reference(reference) = model {
                        reference.research(ui, self.files);
                    } else if let crate::views::Model::Scenes(scenes) = model {
                        scenes.ui(kind, ui, self.files);
                    } else {
                        ui.label("Saved view state requires a newer version.");
                    }
                },
            );
            return;
        }
        match tab {
            Pane::View(kind, index) => self.views.show((*kind, *index), self.saved, self.activities.is_novel(), |view, sources| match view {
                crate::views::Model::Graph(graph) => graph.ui((&kind.key(*index), None), sources, ui, self.runtime, self.files, self.viewport),
                crate::views::Model::Reference(reference) => reference.ui(ui, *index, self.files),
                crate::views::Model::Scenes(scenes) => scenes.ui(*kind, ui, self.files),
                crate::views::Model::Asset(_) | crate::views::Model::Unavailable => {ui.label("This view uses an unsupported state version. Its saved state is preserved.");}
            }),
            Pane::Missing(name) => {
                if let Some(id)=name.strip_prefix("plugin:") && let Some(view)=self.registration.views.iter().find(|v|v.id==id) {
                    let domain=match view.source {Source::Story=>qt_runtime::workspace_graph::Domain::Story,Source::Calls=>qt_runtime::workspace_graph::Domain::Calls};
                    self.views.show_named(name.clone(),crate::views::Kind::Graph,self.saved,self.activities.is_novel(),|model, sources| {
                        if let crate::views::Model::Graph(graph)=model{
                            graph.ui((name,Some(domain)),sources,ui,self.runtime,self.files,self.viewport);
                        } else {ui.label("Saved view state requires a newer version.");}
                    });
                    return;
                }
                ui.heading("View unavailable");
                ui.monospace(name.as_str());
                if !self.remote && ui.button("Workspace packages…").clicked() {
                    *self.manage = true;
                }
                ui.label("This layout keeps the view in place until its provider is available. You can close this tab without closing any documents.");
                if ui.button("Show editor").clicked() {
                    self.files.focus_editor = true;
                }
            }
            Pane::Kinematics => self.simulation.ui(ui,self.viewport),
            Pane::Manuscript => self.manuscript.ui(ui, self.files, &self.registration.actions, self.thread.chat.conversation()),
            Pane::Projects => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(list) = self.projects.ui(ui) {
                        *self.updated = Some(list);
                    }
                    if let Some(project) = self.projects.remove_request.take() {
                        *self.action = Some(Action::RemoveConfigured(Box::new(project)));
                    }
                });
            }
            pane @ (Pane::Index | Pane::Memory | Pane::Mcp | Pane::Workers | Pane::Models) => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.services
                        .panel(ui, self.thread.chat.conversation(), pane.clone())
                });
                if let Some(session) = self.services.take_memory_session()
                    && !session.is_empty()
                    && self.rows.iter().any(|(id, _)| id == &session) {
                    *self.action = Some(Action::Visit(Page::Thread(self.root.clone(), session)));
                }
            }
            Pane::Explorer => self.activity_navigator(ui),
            Pane::Editor => {
                let request = self.files.take_change_request();
                if let Some(action) = self.changes.ui(ui, self.thread.chat.conversation(), request) {
                    match action {
                        crate::files::changes::Action::Open(path, line) => self.files.open_chat_line(path, line),
                        crate::files::changes::Action::Attach(label, diff) => self.thread.chat.attach_context(&label, &diff),
                    }
                }
                self.files.editor(ui, self.activities.is_prose());
                if self.activities.is_prose() && !self.remote {
                    self.thread.chat.passage_review(ui, self.files, self.busy);
                }
            },
            Pane::Assistant => self.companion_panel(ui),
            Pane::Settings => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.thread.chat.showing_tools() {
                        self.pending_reviews(ui);
                    }
                    self.thread.chat.settings(ui);
                });
            }
            Pane::Services => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.services.ui(ui, self.thread.chat.conversation())
                });
            }
            Pane::Compass => self.compass.ui(ui, self.root, self.compass_search, self.action),
            Pane::Threads if !self.show_threads => ui.ctx().request_repaint(),
            Pane::Threads => {
                self.thread_list.ui(ui, self.search, thread_list::List {
                    rows: &self.rows,
                    groups: &self.groups,
                    project_name: self.project_name,
                    selected: &self.thread.id,
                    root: self.root,
                    runtime: self.runtime,
                    action: self.action,
                    running: &self.running_threads,
                    activity: &self.thread_activity,
                    unread: &self.unread_threads,
                });
            }
        }
    }
}
