//! Immediate-mode assistant surface used by the egui workspace.
//!
//! This type deliberately owns only one conversation.  Session switching and
//! runtime activation happen above it, which prevents events from one thread
//! being rendered into another thread's transcript.

mod actions;
mod attachments;
mod commands;
mod completion;
mod editor_extension;
mod external;
mod history;
mod input;
mod margin;
mod preferences;
pub(crate) use preferences::ProjectCatalog;
mod run_status;
mod transcript;
use crate::layouts::Pane;
use actions::{Branches, Dialog, Response};
use async_channel::Receiver;
use base64::Engine as _;
use qt_core::{
    AgentEvent, Conversation,
    activity::RunOutcome,
    message::{ContentBlock, Message, StopReason, UserContent},
    provider::StreamEvent,
    slash::{self, SlashAction, SlashOutcome},
};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct ThreadActivity {
    pub status: Option<String>,
    pub since: Option<std::time::Instant>,
    pub children: Vec<qt_runtime::qt_subagents::SubagentProgress>,
}

type AttachmentReply = (
    Arc<qt_core::policy::WorkspacePolicy>,
    Result<Dropped, String>,
);

enum Dropped {
    PastedImages(Vec<ContentBlock>),
    LiteralPaste(String),
    Image(ContentBlock),
    Mention(String),
}

type StyleReply = Receiver<anyhow::Result<Option<crate::files::Guidance>>>;
#[derive(Default)]
struct StyleReview {
    lookup: Option<StyleReply>,
    preview: Option<crate::files::Guidance>,
    checked: bool,
    prepare: Option<(String, &'static str, crate::files::Guidance, StyleReply)>,
    draft: Option<crate::files::Guidance>,
    send: Option<(String, StyleReply)>,
    requested: bool,
}

/// A live, egui-rendered conversation.
pub struct Chat {
    // The runtime owns services used by the conversation for this surface's
    // lifetime.  It is intentionally retained even though all calls below go
    // through `conversation`.
    runtime: qt_runtime::Runtime,
    conversation: Arc<Conversation>,
    events: Option<crate::wake::Inbox<AgentEvent>>,

    can_steer: bool,
    preparing: Option<Arc<input::Submission>>,
    awaiting_lease: Option<(String, Vec<ContentBlock>)>,
    run_id: Option<String>,
    attachments: Vec<ContentBlock>,
    attachment_rx: crate::wake::Inbox<AttachmentReply>,
    loading_attachments: usize,
    literal_pastes: Vec<String>,
    attachment_tx: async_channel::Sender<AttachmentReply>,
    commands: commands::Results,
    command_rx: crate::wake::Inbox<commands::Update>,
    command_tx: async_channel::Sender<commands::Update>,
    run_status: run_status::RunStatus,
    outcome: Option<RunOutcome>,
    style: StyleReview,
    margin: Option<margin::Note>,
    draft: String,
    external: external::ExternalEditor,
    focus_composer: bool,
    completion: completion::Completion,
    editor_extension: editor_extension::EditorExtension,
    streamed: Option<Vec<ContentBlock>>,
    transcript: transcript::Transcript,
    pages: transcript::History,
    notice: Option<String>,
    reviewed: Option<String>,
    focus_activity: bool,
    preferences: preferences::Preferences,
    history: history::PromptHistory,
    loaded: crate::wake::Inbox<(history::PromptHistory, Option<String>)>,
    pending: Option<crate::wake::Inbox<anyhow::Result<Response>>>,
    /// Only startup dispatches wait for detached command work.
    startup_dispatch: bool,
    startup_barrier: Option<crate::wake::Inbox<()>>,
    /// Let the project drain run-sink events before the next startup line.
    startup_yield: bool,
    pub startup_switch: bool,
    dialog: Option<Dialog>,
    pub requested: Option<Pane>,
    pub quit: bool,
    pub seed: Option<String>,
    pub subsystem: Option<(Pane, String)>,
    pending_copy: Option<String>,
    /// The workspace drains this to replace the session owning this chat.
    pub switch: Option<(Conversation, String)>,
}

impl Chat {
    pub(super) fn transferable_draft(&self) -> bool {
        !self.busy()
            && self.external.pending.is_none()
            && self.external.conflict.is_none()
            && self.loading_attachments == 0
            && self.literal_pastes.is_empty()
            && self.preparing.is_none()
            && self.dialog.is_none()
            && self.margin.is_none()
            && self.reviewed.is_none()
            && self.style.lookup.is_none()
            && self.style.preview.is_none()
            && self.style.prepare.is_none()
            && self.style.draft.is_none()
            && self.style.send.is_none()
            && !self.style.requested
    }

    pub(super) fn take_plain_draft(&mut self) -> (String, Vec<ContentBlock>) {
        (
            std::mem::take(&mut self.draft),
            std::mem::take(&mut self.attachments),
        )
    }

    pub(super) fn shared_conversation(&self) -> Arc<Conversation> {
        self.conversation.clone()
    }

    pub fn new(
        runtime: qt_runtime::Runtime,
        conversation: Conversation,
        project_catalog: ProjectCatalog,
    ) -> Self {
        let (attachment_tx, attachment_rx) = async_channel::unbounded();
        let (command_tx, command_rx) = async_channel::unbounded();
        let conversation = Arc::new(conversation);
        let (tx, loaded) = async_channel::bounded(1);
        let store = conversation.engine().prompt_history();
        let session = conversation.prompt_history();
        let history = history::PromptHistory::new(session.clone(), store.max_entries());
        if !runtime.options().no_session {
            std::thread::spawn(move || {
                let _ = tx.send_blocking(history::PromptHistory::load(&store, &session));
            });
        }
        Self {
            preferences: preferences::Preferences::new(
                runtime.clone(),
                conversation.clone(),
                project_catalog,
            ),
            runtime,
            conversation,
            history,
            loaded: loaded.into(),
            style: Default::default(),
            margin: None,
            pending: None,
            startup_dispatch: false,
            startup_barrier: None,
            startup_yield: false,
            startup_switch: false,
            dialog: None,
            requested: None,
            quit: false,
            seed: None,
            subsystem: None,
            events: None,
            can_steer: false,
            preparing: None,
            awaiting_lease: None,
            run_id: None,
            attachments: Vec::new(),
            attachment_rx: attachment_rx.into(),
            loading_attachments: 0,
            literal_pastes: vec![],
            attachment_tx,
            commands: Default::default(),
            command_rx: command_rx.into(),
            command_tx,
            run_status: Default::default(),
            outcome: None,
            draft: String::new(),
            external: Default::default(),
            focus_composer: false,
            completion: Default::default(),
            editor_extension: Default::default(),
            streamed: None,
            transcript: Default::default(),
            pages: Default::default(),
            notice: None,
            reviewed: None,
            focus_activity: false,
            pending_copy: None,
            switch: None,
        }
    }

    pub fn conversation(&self) -> &Conversation {
        self.conversation.as_ref()
    }
    pub fn receiving(&self) -> bool {
        // Do not attach the next queued stream until the preceding terminal
        // activity record is durable.
        self.events.is_some() || self.pending.is_some() || self.awaiting_lease.is_some()
    }
    pub fn needs_first_poll(&self) -> bool {
        self.external.needs_first_poll()
            || self.loaded.needs_first_poll()
            || self.startup_yield
            || self
                .startup_barrier
                .as_ref()
                .is_some_and(crate::wake::Inbox::needs_first_poll)
            || self
                .events
                .as_ref()
                .is_some_and(crate::wake::Inbox::needs_first_poll)
            || self
                .pending
                .as_ref()
                .is_some_and(crate::wake::Inbox::needs_first_poll)
    }

    pub fn busy(&self) -> bool {
        self.startup_switch
            || self.startup_yield
            || self.startup_barrier.is_some()
            || self.receiving()
            || self.conversation.is_running()
            || self.conversation.is_bash_running()
    }
    pub fn outcome(&self) -> Option<RunOutcome> {
        self.outcome
    }

    pub(super) fn thread_activity(&self) -> ThreadActivity {
        let (status, since, children) = self.transcript.activity();
        ThreadActivity {
            status,
            since,
            children,
        }
    }

    /// The active activity lease, or the most recently completed one.
    pub fn run_id(&self) -> Option<&str> {
        self.run_id.as_deref()
    }

    /// Attach an already-started run (used by startup prompts and Continue).
    pub fn attach(&mut self, events: Receiver<AgentEvent>) {
        self.run_id = None;
        self.can_steer = false;
        self.events = Some(events.into());
        self.outcome = None;
        self.streamed = None;
    }

    /// Start a prompt, or steer an active run.  The engine performs all IO on
    /// its Tokio runtime; this method only creates/polls channel handles.
    pub fn enqueue(&mut self, text: String, images: Vec<ContentBlock>) {
        self.submit(text, images, None);
    }

    /// Startup lines are ordered through command completion as well as runs.
    pub fn enqueue_startup(&mut self, text: String, images: Vec<ContentBlock>) {
        self.submit(text, images, None);
        self.startup_dispatch = self.pending.is_some();
    }

    fn submit(&mut self, text: String, images: Vec<ContentBlock>, mode: Option<input::Mode>) {
        if self.pending.is_some()
            || (mode.is_some()
                && (self.loading_attachments != 0 || !self.literal_pastes.is_empty()))
            || self.awaiting_lease.is_some()
            || (self.events.is_some() && !self.can_steer)
        {
            self.notice = Some("Please wait for the current action.".into());
            self.restore_prompt(text, images);
            return;
        }
        self.history
            .set_limit(self.conversation.engine().settings().prompt_history_limit());
        self.history.push(&text);
        if !self.runtime.options().no_session && !text.trim().is_empty() {
            let c = self.conversation.clone();
            let prompt = text.clone();
            let tx = self.command_tx.clone();
            std::thread::spawn(move || {
                if let Err(e) = c
                    .record_prompt(&prompt)
                    .and_then(|_| c.engine().prompt_history().append(&prompt))
                {
                    let _ = tx.try_send(commands::Update::Warning(format!(
                        "History unavailable · {e}"
                    )));
                }
            });
        }
        if images.is_empty()
            && self.attachments.is_empty()
            && !matches!(mode, Some(input::Mode::FollowUp))
            && matches!(text.trim_start().as_bytes().first(), Some(b'/' | b'!'))
            && self.slash(&text)
        {
            self.draft.clear();
            return;
        }
        if let Some(mode) = mode {
            self.prepare_input(text, mode);
        } else {
            self.send_prompt(text, images);
        }
    }

    /// Dispatch a prompt without interpreting it as another local command.
    /// Expanded prompt templates may legitimately start with `/`.
    fn send_prompt(&mut self, text: String, images: Vec<ContentBlock>) {
        // Startup and reviewed prompts must not drain unrelated composer attachments.
        let result = if self.busy() {
            self.conversation.steer(&text, images.clone()).map(|_| None)
        } else {
            self.conversation.prompt(&text, images.clone()).map(Some)
        };
        match result {
            Ok(Some(events)) => {
                self.awaiting_lease = Some((text, images));
                self.attach(events);
            }
            Ok(None) => (),
            Err(error) => {
                self.notice = Some(format!("{error:#}"));
                self.restore_prompt(text, images);
            }
        }
    }

    /// Read and prepare a dropped image off the UI thread.  Non-image files
    /// become an `@path` reference in the draft, matching Pi's useful default.
    pub fn attach_file(&mut self, path: PathBuf) {
        let auto_resize = self.conversation.engine().settings().image_auto_resize();
        let tx = self.attachment_tx.clone();
        let engine = self.conversation.engine();
        self.loading_attachments += 1;
        let scope = engine.workspace_policy();
        let policy = scope.clone();
        let cwd = engine.cwd().to_owned();
        let local = engine.ssh_workspace().is_none() && engine.workspace_profile().is_none();
        self.conversation.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                if !local {
                    return Err("File drops require a local project with project tools.".into());
                }
                let path = policy.check(&path).map_err(|e| e.to_string())?;
                let bytes = std::fs::read(&path)
                    .map_err(|error| format!("reading {}: {error}", path.display()))?;
                let Some(format) = qt_core::images::sniff_format(&bytes) else {
                    let shown = path.strip_prefix(&cwd).unwrap_or(&path).to_string_lossy();
                    if shown.contains(['"', '\r', '\n']) {
                        return Err("This filename cannot be quoted.".into());
                    }
                    return Ok(Dropped::Mention(format!("@\"{shown}\"")));
                };
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                qt_core::images::prepare_image(&data, format.mime_type(), auto_resize)
                    .map(|(block, _)| Dropped::Image(block))
                    .map_err(|error| format!("preparing {}: {error}", path.display()))
            })
            .await
            .map_err(|error| format!("attachment worker stopped: {error}"));
            let _ = tx.send((scope, result.and_then(|result| result))).await;
        });
    }

    /// Small, local subset of Pi's built-in commands.  Session and extension
    /// commands remain owned by the runtime-level command dispatcher.
    pub(crate) fn slash(&mut self, input: &str) -> bool {
        if self.session_control(input) {
            return true;
        }
        if let Some(command) = input.trim().strip_prefix("!!") {
            return self.run_bash(command, true);
        }
        if let Some(command) = input.trim().strip_prefix('!') {
            return self.run_bash(command, false);
        }
        let input = input.to_owned();
        let runtime = self.runtime.clone();
        self.task(move |c| {
            let title = input
                .split_whitespace()
                .next()
                .unwrap_or("Command")
                .to_owned();
            Ok(Response::NamedCommand(
                title,
                slash::dispatch_with_reload(&c, &input, || runtime.reload()),
            ))
        });
        true
    }
    fn dispatched(&mut self, title: &str, outcome: SlashOutcome) {
        if title == "/reload" {
            self.preferences.project_catalog.invalidate();
        }
        match outcome {
            SlashOutcome::Output(lines) => self.commands.record(title, lines.join("\n")),
            SlashOutcome::Prompt(prompt) => self.send_prompt(prompt, Vec::new()),
            SlashOutcome::Run { lines, events } => {
                self.commands.record(title, lines.join("\n"));
                self.attach(events);
            }
            SlashOutcome::Action(action) => self.handle_slash_action(action),
            SlashOutcome::Task(task) => self.surface_task(title, task),
            SlashOutcome::Refresh { listing, .. } => {
                let catalog = self.preferences.project_catalog.clone();
                self.spawn_command("/model refresh", async move {
                    match listing.await {
                        Ok(listing) => {
                            catalog.refresh_completed();
                            let mut report = format!(
                                "Model refresh completed for {} provider(s).",
                                listing.len()
                            );
                            for (provider, result) in listing {
                                let detail = match result {
                                    Ok(models) => format!("{} models", models.len()),
                                    Err(error) => format!("Unavailable · {error}"),
                                };
                                report.push_str(&format!("\n{provider} · {detail}"));
                            }
                            report
                        }
                        Err(error) => format!("Model refresh failed: {error}"),
                    }
                });
            }
            SlashOutcome::SwitchConversation {
                conversation,
                message,
            } => {
                self.startup_switch = self.startup_dispatch;
                self.switch = Some((conversation, message));
            }
            SlashOutcome::Copy { text, lines } => {
                self.pending_copy = Some(text);
                self.commands.record(title, lines.join("\n"));
            }
        }
    }

    fn surface_task(
        &mut self,
        title: &str,
        task: tokio::task::JoinHandle<anyhow::Result<Vec<String>>>,
    ) {
        self.spawn_command(title, async move {
            match task.await {
                Ok(Ok(lines)) => lines.join("\n"),
                Ok(Err(error)) => format!("Command failed: {error:#}"),
                Err(error) => format!("Command task stopped: {error}"),
            }
        });
    }

    /// Keep interactive commands nonblocking. A startup command alone holds
    /// the next startup line until its work has returned, even on failure.
    fn spawn_command(
        &mut self,
        title: &str,
        work: impl std::future::Future<Output = String> + Send + 'static,
    ) {
        let id = self.commands.start(title);
        let tx = self.command_tx.clone();
        let done = if self.startup_dispatch {
            let (done, waiting) = async_channel::bounded(1);
            self.startup_barrier = Some(waiting.into());
            Some(done)
        } else {
            None
        };
        self.conversation.engine().spawn(async move {
            let message = work.await;
            let _ = tx.send(commands::Update::Finished(id, message)).await;
            if let Some(done) = done {
                let _ = done.send(()).await;
            }
        });
    }

    fn run_bash(&mut self, command: &str, exclude_from_context: bool) -> bool {
        match self.conversation.run_bash(command, exclude_from_context) {
            Ok(bash) => {
                let (tx, rx) = async_channel::bounded(1);
                self.run_status
                    .shell(command.trim().into(), bash.output, rx);
                self.conversation.engine().spawn(async move {
                    let result = bash
                        .result
                        .await
                        .map_err(|error| format!("Command task stopped: {error}"));
                    let _ = tx.send(result).await;
                });
            }
            Err(error) => self.notice = Some(format!("{error:#}")),
        }
        true
    }

    fn handle_slash_action(&mut self, action: SlashAction) {
        match action {
            SlashAction::SelectModel { .. } => self.preferences.action(action),
            SlashAction::ResumeSession => self.requested = Some(Pane::Threads),
            SlashAction::Quit => self.quit = true,
            SlashAction::OpenTree { hint } => self.dialog = Some(Dialog::Tree(Branches::new(hint))),
            SlashAction::ForkFromMessage { messages } => self.dialog = Some(Dialog::Fork(messages)),
            SlashAction::ImportMissingCwd {
                path,
                session_cwd,
                fallback_cwd,
            } => {
                self.dialog = Some(Dialog::Missing {
                    path,
                    cwd: session_cwd,
                    fallback: fallback_cwd,
                })
            }
            SlashAction::Subsystem { command, arguments } => {
                let pane = match command.as_str() {
                    "llama" | "ollama" => Pane::Models,
                    "memory" => Pane::Memory,
                    "mcp" => Pane::Mcp,
                    "index" => Pane::Index,
                    "subagent" => Pane::Workers,
                    _ => Pane::Services,
                };
                if arguments.is_empty() || matches!(command.as_str(), "ollama" | "memory") {
                    self.requested = Some(pane.clone());
                    self.subsystem = Some((pane, format!("{command} {arguments}")));
                    return;
                }
                let runtime = self.runtime.clone();
                let conversation = self.conversation.clone();
                let command = command.clone();
                self.spawn_command(&format!("/{command}"), async move {
                    let response = runtime
                        .run_subsystem_command(&conversation, &command, &arguments)
                        .await;
                    response.lines.join("\n")
                });
            }
            SlashAction::Extension {
                name, arguments, ..
            } => {
                let runtime = self.runtime.clone();
                let owner = self.conversation.session_id();
                self.spawn_command(&format!("/{name}"), async move {
                    match tokio::task::spawn_blocking(move || {
                        qt_core::harness::hooks::with_hook_session(Some(&owner), || {
                            runtime.run_extension_command(&name, &arguments)
                        })
                    })
                    .await
                    {
                        Ok(Ok(lines)) => lines.join("\n"),
                        Ok(Err(error)) => format!("Extension command failed: {error:#}"),
                        Err(error) => format!("Extension command stopped: {error}"),
                    }
                });
            }
            other => {
                self.preferences.action(other);
                self.requested = Some(Pane::Settings);
            }
        }
    }

    /// Drain events without awaiting.  Call once per egui frame.
    pub fn poll(&mut self, wake: &std::task::Waker, stream_wake: &std::task::Waker) {
        self.startup_yield = false;
        self.poll_action(wake);
        if self.pending.is_none() {
            self.startup_dispatch = false;
        }
        if self.startup_barrier.as_mut().is_some_and(|barrier| {
            !matches!(barrier.poll(wake), Err(async_channel::TryRecvError::Empty))
        }) {
            self.startup_barrier = None;
            self.startup_yield = true;
        }
        self.run_status.poll(wake);
        self.poll_external_editor(wake);
        if let Ok((history, warning)) = self.loaded.poll(wake) {
            self.history = history;
            if warning.is_some() {
                self.notice = warning;
            }
        }
        while let Ok(message) = self.command_rx.poll(wake) {
            match message {
                commands::Update::Finished(id, text) => self.commands.finish(id, text),
                commands::Update::Warning(message) => self.notice = Some(message),
            }
        }
        while let Ok((policy, result)) = self.attachment_rx.poll(wake) {
            self.loading_attachments = self.loading_attachments.saturating_sub(1);
            let engine = self.conversation.engine();
            if !input::Submission::local(engine) || policy != engine.workspace_policy() {
                self.notice = Some("Workspace access changed. Attach the item again.".into());
                continue;
            }
            match result {
                Ok(Dropped::PastedImages(blocks)) => self.attachments.extend(blocks),
                Ok(Dropped::LiteralPaste(text)) => self.literal_pastes.push(text),
                Ok(Dropped::Image(block)) => self.attachments.push(block),
                Ok(Dropped::Mention(path)) => {
                    if !self.draft.is_empty() {
                        self.draft.push(' ');
                    }
                    self.draft.push_str(&path);
                }
                Err(error) => self.notice = Some(error),
            }
        }
        loop {
            let event = self
                .events
                .as_mut()
                .and_then(|rx| rx.poll(stream_wake).ok());
            let Some(event) = event else { break };
            self.apply_event(event);
        }
        if self.events.as_ref().is_some_and(|rx| rx.drained()) {
            self.events = None;
            self.can_steer = false;
            let outcome = *self.outcome.get_or_insert(RunOutcome::Interrupted);
            if let Some((text, images)) = self.awaiting_lease.take() {
                self.restore_prompt(text, images);
                if outcome == RunOutcome::Interrupted {
                    self.notice =
                        Some("Activity worker stopped before sending. Draft restored.".into());
                }
            }
        }
    }

    fn apply_event(&mut self, event: AgentEvent) {
        self.pages.observe(&event);
        self.transcript.observe(&event);
        match event {
            AgentEvent::ActivityStarted(id) => self.run_id = Some(id),
            AgentEvent::ActivityFinished(outcome) => {
                self.can_steer = false;
                self.outcome = Some(outcome);
            }
            AgentEvent::AgentStart => {
                self.can_steer = true;
                self.awaiting_lease = None;
            }
            AgentEvent::AssistantStart => self.streamed = Some(Vec::new()),
            AgentEvent::Stream(delta) => self.apply_stream(delta),
            AgentEvent::MessageEnd(Message::Assistant(message)) => {
                self.transcript
                    .finish_thinking(&self.conversation, &message);
                if message.stop_reason == StopReason::Error {
                    self.outcome = Some(RunOutcome::Failed);
                }
                self.streamed = None;
            }
            AgentEvent::Warning(message) => self.notice = Some(message),
            AgentEvent::AgentEnd { aborted, .. } => {
                self.run_status.end_retry();
                self.can_steer = false;
                self.outcome = Some(if aborted {
                    RunOutcome::Cancelled
                } else {
                    self.outcome.unwrap_or(RunOutcome::Completed)
                });
                self.streamed = None;
                self.events = None;
            }
            AgentEvent::RetryStart {
                attempt,
                max_attempts,
                delay_ms,
                error,
            } => {
                self.outcome = None;
                self.run_status
                    .retry(attempt, max_attempts, delay_ms, error);
            }
            AgentEvent::RetryEnd {
                success,
                final_error,
                ..
            } => {
                self.run_status.end_retry();
                if !success && let Some(error) = final_error {
                    self.notice = Some(error);
                }
            }
            AgentEvent::CompactionStart { .. } => self.notice = Some("Compacting context…".into()),
            AgentEvent::CompactionEnd { error, aborted, .. } => {
                if let Some(error) = error {
                    self.notice = Some(error);
                } else if self.notice.as_deref() == Some("Compacting context…") {
                    self.notice = aborted.then(|| "Compaction cancelled.".into());
                }
            }
            _ => {}
        }
    }

    fn apply_stream(&mut self, event: StreamEvent) {
        let blocks = self.streamed.get_or_insert_with(Vec::new);
        match event {
            StreamEvent::BlockStart { index, block } => {
                while blocks.len() <= index {
                    blocks.push(ContentBlock::text(""));
                }
                blocks[index] = block;
            }
            StreamEvent::TextDelta { index, delta } => append_delta(blocks, index, delta, false),
            StreamEvent::ThinkingDelta { index, delta } => append_delta(blocks, index, delta, true),
            StreamEvent::ToolArgsDelta { .. } => {}
        }
    }

    pub(super) fn restore_prompt(&mut self, text: String, mut images: Vec<ContentBlock>) {
        images.append(&mut self.attachments);
        self.attachments = images;
        if !self.draft.is_empty() {
            self.draft.insert(0, '\n');
        }
        self.draft.insert_str(0, &text);
    }

    pub(crate) fn restore_queue(&mut self) {
        if self.style.draft.is_some() {
            return;
        }
        let (queue, mut attachments) = self.conversation.take_composer_queue();
        attachments.append(&mut self.attachments);
        self.attachments = attachments;
        if queue.steering.is_empty() && queue.follow_up.is_empty() {
            return;
        }
        self.draft = queue
            .steering
            .into_iter()
            .chain(queue.follow_up)
            .chain(std::iter::once(std::mem::take(&mut self.draft)).filter(|s| !s.is_empty()))
            .collect::<Vec<_>>()
            .join("\n\n");
        self.focus_composer();
    }

    pub(crate) fn queue_follow_up(&mut self) {
        if self.style.draft.is_none()
            && self.can_steer
            && self.conversation.is_running()
            && (!self.draft.trim().is_empty() || !self.attachments.is_empty())
        {
            let text = std::mem::take(&mut self.draft);
            self.submit(text, Vec::new(), Some(input::Mode::FollowUp));
        }
    }

    pub(super) fn focus_composer(&mut self) {
        self.focus_composer = true;
    }

    pub(super) fn can_prepare_command(&self) -> bool {
        self.draft.is_empty()
            && self.attachments.is_empty()
            && self.loading_attachments == 0
            && self.literal_pastes.is_empty()
            && self.style.draft.is_none()
    }

    pub(super) fn prepare_command(&mut self, command: &str) -> bool {
        if !self.can_prepare_command() {
            return false;
        }
        self.draft = format!("/{command} ");
        self.focus_composer();
        true
    }

    /// Focus a read-only label. The key used to jump must never activate
    /// a proposal action or send a draft.
    pub fn focus_activity(&mut self, review: Option<String>) {
        self.reviewed = review;
        self.focus_activity = true;
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mut files: Option<&mut crate::files::Files>,
        project_busy: bool,
        excerpts: bool,
    ) {
        self.transcript.local = files.is_some();
        let title = ui
            .horizontal_wrapped(|ui| {
                if let Some(files) = files.as_deref_mut() {
                    files.assistant_profile(ui, project_busy);
                    if excerpts {
                        self.excerpt_ui(ui, files);
                        self.attach_menu(ui, files);
                    }
                }
                if self.busy() && ui.button("Stop").clicked() {
                    self.conversation.abort();
                }
                self.session_menu(ui);
                self.conversation
                    .name()
                    .or_else(|| self.focus_activity.then(|| "Conversation".to_owned()))
                    .map(|name| {
                        ui.add(
                            egui::Label::new(name)
                                .truncate()
                                .selectable(false)
                                .sense(egui::Sense::focusable_noninteractive()),
                        )
                    })
            })
            .inner;

        // Allocate the composer first in the height budget.  ScrollArea will
        // otherwise consume the remaining clip rect and hide the composer
        // below the window on long transcripts.
        let presenter = self.runtime.extension_ui();
        self.transcript.hidden_label = presenter.hidden_thinking_label();
        let working = self.events.as_ref().and_then(|_| presenter.working_line());
        let widgets = presenter.widget_lines();
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let extra_rows = widgets.len() + usize::from(working.is_some());
        let composer_height = 128.0
            + extra_rows.min(4) as f32 * row_height
            + self.completion.height()
            + if self.attachments.is_empty() {
                0.0
            } else {
                24.0
            };
        let transcript_height = (ui.available_height() - composer_height).max(48.0);
        self.pages.prepare(&self.conversation);
        let scroll = egui::ScrollArea::vertical()
            .id_salt((self.conversation.session_id(), self.pages.generation))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(transcript_height)
            .show(ui, |ui| {
                let live = self.receiving();
                let fork = ui
                    .push_id(self.conversation.session_id(), |ui| {
                        self.transcript.show(
                            ui,
                            &mut self.pages,
                            self.runtime.extensions(),
                            &self.conversation,
                            self.streamed.as_deref(),
                            live,
                        )
                    })
                    .inner;
                if let Some(id) = fork {
                    self.task(move |c| {
                        let fork = c.fork(&id, false)?;
                        Ok(Response::Fork(fork.conversation, fork.selected_text))
                    });
                }
                self.review_ui(ui);
                let queued = self.conversation.queue();
                if !queued.steering.is_empty() || !queued.follow_up.is_empty() {
                    for msg in &queued.steering {
                        ui.label(format!("Steering · {msg}"));
                    }
                    for msg in &queued.follow_up {
                        ui.label(format!("Follow-up · {msg}"));
                    }
                    if ui
                        .add_enabled(
                            self.style.draft.is_none(),
                            egui::Button::new("Restore queued messages to draft"),
                        )
                        .on_hover_text("Alt+Up")
                        .clicked()
                    {
                        self.restore_queue();
                    }
                }

                self.commands.show(ui);
                self.run_status.show(ui);
                if self.notice.as_deref() == Some(transcript::REASONING_LIMIT_WARNING)
                    && self.pages.presents_reasoning_limit(&self.conversation)
                {
                    self.notice = None;
                }
                if let Some(notice) = &self.notice {
                    ui.separator();
                    run_status::show_notice(ui, notice);
                    if ui.small_button("Dismiss").clicked() {
                        self.notice = None;
                    }
                }
            });
        self.pages.scroll(&scroll);
        if let Some(image) = transcript::take_attachment(ui.ctx(), &self.conversation.session_id())
        {
            self.attachments.push(image);
        }
        if let (Some(files), Some((path, line))) = (files, self.transcript.open.take()) {
            files.open_chat_line(path, line);
        }
        ui.separator();
        self.attachment_strip(ui);
        if let Some(line) = working {
            ui.horizontal(|ui| {
                let animate = ui.style().animation_time > 0.0;
                match line.frame {
                    None if animate => {
                        crate::wake::progress(ui);
                    }
                    Some(frame) if !frame.is_empty() => {
                        ui.add(egui::Label::new(egui::RichText::new(frame).monospace()).truncate());
                    }
                    _ => {}
                }
                ui.add(egui::Label::new(egui::RichText::new(line.message).weak()).truncate());
                if animate && let Some(delay) = line.repaint_after {
                    crate::wake::custom_frame(ui.ctx(), delay, self.conversation.engine());
                }
            });
        }
        if !widgets.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("extension-widgets")
                .max_height(3.0 * row_height)
                .show(ui, |ui| {
                    for line in widgets {
                        ui.weak(line);
                    }
                });
        }
        if let Some(text) = presenter.sync_editor(&self.draft) {
            self.draft = text;
        }
        if self.editor_extension.show(ui, presenter.as_ref()) {
            return;
        }
        // If a proposal expired while its thread was opening, keep focus
        // on the destination heading rather than another proposal.
        if std::mem::take(&mut self.focus_activity)
            && let Some(title) = title
        {
            title.request_focus();
        }
        let composer_id = ui.make_persistent_id("chat-composer");
        let navigation = ui.input(|input| {
            [
                egui::Key::Tab,
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::Enter,
                egui::Key::Escape,
            ]
            .into_iter()
            .any(|key| input.key_pressed(key))
        });
        let focused = ui.memory(|memory| {
            memory.has_focus(composer_id)
                || (navigation && memory.had_focus_last_frame(composer_id))
        });
        if focused {
            self.image_paste(ui);
        }
        let completing = self.completion.show(
            ui,
            &mut self.draft,
            &self.conversation,
            &self.runtime,
            focused,
            composer_id,
        );
        if focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::G)) {
            self.start_external_editor();
        }
        if focused && !completing && self.completion.height() == 0. {
            self.history
                .set_limit(self.conversation.engine().settings().prompt_history_limit());
            self.composer_history(ui, composer_id);
        }
        // Consume plain Enter before TextEdit sees it, avoiding a transient
        // newline in a submitted message. Shift+Enter remains untouched.
        let send = focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let stop = (focused || ui.memory(|m| m.had_focus_last_frame(composer_id)))
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::ScrollArea::vertical()
            .id_salt("composer-scroll")
            .max_height(72.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let composer = ui.add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .desired_width(f32::INFINITY)
                        .desired_rows(4)
                        .lock_focus(self.completion.height() > 0.)
                        .id(composer_id)
                        .hint_text("Message qt…"),
                );
                ui.ctx().accesskit_node_builder(composer.id, |node| {
                    node.set_label("Message qt");
                });
                if std::mem::take(&mut self.focus_composer) {
                    composer.request_focus();
                }
            });
        self.external_editor_ui(ui.ctx());
        self.history.on_text_changed(&self.draft);
        if stop {
            self.conversation.abort();
            self.conversation.abort_bash();
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy() || (self.events.is_some() && self.can_steer),
                    egui::Button::new(if !self.busy() {
                        "Send"
                    } else if self.can_steer {
                        "Steer"
                    } else {
                        "Waiting…"
                    }),
                )
                .clicked()
                || send
            {
                if self.style.draft.is_some() {
                    if self.runtime.engine().workspace_profile().is_none() {
                        self.notice = Some(
                            "Select fiction assistance to send this Writer Style draft.".into(),
                        );
                    } else if self.style.send.is_none() {
                        self.style.requested = true;
                    }
                } else {
                    let text = std::mem::take(&mut self.draft);
                    let mode = if self.can_steer {
                        input::Mode::Steer
                    } else {
                        input::Mode::Prompt
                    };
                    self.submit(text, Vec::new(), Some(mode));
                }
            }
            if self.style.draft.is_none()
                && self.can_steer
                && self.conversation.is_running()
                && ui.button("Follow up").on_hover_text("Alt+Enter").clicked()
            {
                self.queue_follow_up();
            }
            if let Some(outcome) = self.outcome {
                ui.label(format!("{outcome:?}"));
            }
        });
        self.dialog(ui.ctx());
        if let Some(text) = self.pending_copy.take() {
            ui.ctx().copy_text(text);
        }
    }

    pub(crate) fn review_ui(&mut self, ui: &mut egui::Ui) {
        let pending: Vec<_> = self
            .conversation
            .engine()
            .mutation_queue()
            .pending()
            .into_iter()
            .filter(|mutation| {
                self.conversation
                    .engine()
                    .mutation_queue()
                    .session(&mutation.id)
                    .is_none_or(|session| session == self.conversation.session_id())
            })
            .collect();
        let applied = self.conversation.applied_changes();
        if self.reviewed.as_deref().is_some_and(|id| {
            !pending.iter().any(|mutation| mutation.id.as_str() == id)
                && !applied.iter().any(|change| change.as_str() == id)
        }) {
            self.reviewed = None;
        }
        if self.reviewed.is_some() && ui.small_button("Show all changes").clicked() {
            self.reviewed = None;
        }
        for mutation in pending {
            if self
                .reviewed
                .as_deref()
                .is_some_and(|id| id != mutation.id.as_str())
            {
                continue;
            }
            ui.group(|ui| {
                ui.strong(format!("Review {} · {}", mutation.tool_name, mutation.id));
                let summary = ui.add(
                    egui::Label::new(&mutation.summary)
                        .sense(egui::Sense::focusable_noninteractive()),
                );
                if self.focus_activity && self.reviewed.as_deref() == Some(mutation.id.as_str()) {
                    summary.request_focus();
                    summary.scroll_to_me(Some(egui::Align::Center));
                    self.focus_activity = false;
                }
                if let Some(label) = self.conversation.decision_label(&mutation.id) {
                    ui.weak(label);
                }
                if let Some(base) = self
                    .conversation
                    .engine()
                    .mutation_queue()
                    .base_revision(&mutation.id)
                {
                    ui.weak(base);
                }
                ui.collapsing("Proposed arguments", |ui| {
                    ui.monospace(
                        serde_json::to_string_pretty(&mutation.arguments).unwrap_or_default(),
                    );
                });
                ui.add_enabled_ui(!self.busy(), |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Approve").clicked() {
                            let id = mutation.id.clone();
                            self.task(move |c| {
                                let handle = c.execute_approved_mutation(&id)?;
                                let out = c.engine().block_on(handle)?;
                                Ok(Response::Message(format!(
                                    "{} · {}",
                                    if out.is_error {
                                        "Approval failed"
                                    } else {
                                        "Applied"
                                    },
                                    out.text_content()
                                )))
                            });
                        }
                        if ui.button("Reject").clicked() {
                            let id = mutation.id.clone();
                            self.task(move |c| {
                                let handle = c.reject_mutation(&id)?;
                                c.engine().block_on(handle)??;
                                Ok(Response::Message("Request rejected.".into()))
                            });
                        }
                    })
                });
            });
        }
        for id in applied {
            if self
                .reviewed
                .as_deref()
                .is_some_and(|selected| selected != id.as_str())
            {
                continue;
            }
            ui.group(|ui| {
                ui.strong("Reviewed change applied");
                ui.label(&id);
                if let Some((change, checkpoint)) = self
                    .conversation
                    .engine()
                    .mutation_queue()
                    .checkpoint_ids(&id)
                {
                    ui.weak(format!(
                        "Change {} · checkpoint {}",
                        &change[..8],
                        &checkpoint[..8]
                    ))
                    .on_hover_text(format!("Change {change}\nCheckpoint {checkpoint}"));
                }
                ui.horizontal(|ui| {
                    if self.conversation.is_current_change(&id)
                        && ui
                            .add_enabled(!self.busy(), egui::Button::new("Continue"))
                            .clicked()
                    {
                        let id = id.clone();
                        self.task(move |c| {
                            let events = c.engine().block_on(c.continue_after_change(&id))?;
                            Ok(Response::Command(SlashOutcome::Run {
                                lines: vec![],
                                events,
                            }))
                        });
                    }
                    if ui
                        .add_enabled(!self.busy(), egui::Button::new("Undo"))
                        .clicked()
                    {
                        let id = id.clone();
                        self.task(move |c| {
                            let handle = c.undo_change(id)?;
                            c.engine().block_on(handle)??;
                            Ok(Response::Message("Restored previous contents.".into()))
                        });
                    }
                });
            });
        }
    }

    pub fn model_button(&mut self, ui: &mut egui::Ui) {
        if let Some(model) = self.preferences.model_button(ui, self.pending.is_none()) {
            self.task(move |conversation| {
                let engine = conversation.engine();
                anyhow::ensure!(
                    engine
                        .provider(&model.provider)
                        .is_some_and(|p| p.is_ready()),
                    "Provider no longer available for {model}"
                );
                conversation.set_model(model.clone());
                engine.set_default_model(&model)?;
                Ok(Response::Message(format!("Selected {model}")))
            });
        }
    }

    pub fn showing_tools(&self) -> bool {
        self.preferences.showing_tools()
    }

    pub fn finish_accounts_frame(&mut self) {
        self.preferences.finish_accounts_frame();
    }

    pub fn settings(&mut self, ui: &mut egui::Ui) {
        self.preferences.ui(ui);
        if let Some(cmd) = self.preferences.command.take() {
            self.slash(&cmd);
        }
    }
    /// Preparing a writing prompt is separate from dispatching a provider request.
    pub fn excerpt_ui(&mut self, ui: &mut egui::Ui, files: &crate::files::Files) {
        if self.draft.is_empty() {
            self.style.draft = None;
        }
        if self.runtime.engine().workspace_profile().is_none() {
            self.style = StyleReview {
                draft: self.style.draft.take(),
                ..Default::default()
            };
            return;
        }
        if std::mem::take(&mut self.style.requested) {
            self.style.send = Some((self.draft.clone(), files.check_style()));
        }
        if let Some((draft, rx)) = &self.style.send {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Ok(Ok(Some(notes)))
                    if self.style.draft.as_ref() == Some(&notes)
                        && *draft == self.draft
                        && !self.busy()
                        && self.attachments.is_empty() =>
                {
                    let text = std::mem::take(&mut self.draft);
                    self.style.draft = None;
                    self.enqueue(text, Vec::new());
                }
                Ok(Err(e)) => self.notice = Some(format!("{e:#}")),
                _ => {
                    self.notice = Some(
                        "Review the draft, evidence and active profile again before sending."
                            .into(),
                    )
                }
            }
            self.style.send = None;
        }
        if let Some((passage, task, expected, rx)) = &self.style.prepare {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Ok(Ok(Some(notes)))
                    if &notes == expected
                        && !self.busy()
                        && self.draft.is_empty()
                        && self.attachments.is_empty()
                        && files.selected_excerpt() == Some(passage.as_str()) =>
                {
                    self.draft = format!("{task}\n\n{}\n\n{passage}", notes.notes);
                    self.style.draft = Some(notes);
                }
                Ok(Err(e)) => self.notice = Some(format!("{e:#}")),
                _ => {
                    self.notice = Some(
                        "Selection, guidance or draft changed. Prepare the review again.".into(),
                    )
                }
            }
            self.style.prepare = None;
        }
        let mut opened = false;
        ui.menu_button("Review selection…", |ui| {
            opened=true;
            ui.set_width(300.);
            let Some(text) = files.selected_excerpt() else {
                ui.label("Select a passage in the editor first.");
                return;
            };
            if text.len() > 64 * 1024 {
                ui.label("Select a shorter passage (up to 64 KiB).");
                return;
            }
            ui.strong("Selected passage");
            egui::ScrollArea::vertical().max_height(190.).show(ui, |ui| {
                ui.label(text);
            });
            ui.separator();
            if self.busy() || !self.draft.is_empty() || !self.attachments.is_empty() {
                ui.label("Finish the current request or clear the composer first.");
                return;
            }
            ui.weak("Review the draft before sending. This conversation’s history still applies.");
            if ui.button("Prepare review draft").clicked() {
                self.draft = format!("Review this passage for clarity, voice and continuity. Suggest edits without rewriting the whole passage.\n\n{text}");
                ui.close();
            }
            if files.has_writer_style() && !self.style.checked{
                let rx=self.style.lookup.get_or_insert_with(||files.check_style());
                match rx.try_recv(){
                    Err(async_channel::TryRecvError::Empty)=>{ui.spinner();return;}
                    Ok(Ok(profile))=>self.style.preview=profile,
                    Ok(Err(e))=>self.notice=Some(format!("{e:#}")),
                    _=>{}
                }
                self.style.checked=true;
            }
            if let Some(notes)=&self.style.preview{
                ui.separator();
                if notes.stale{ui.colored_label(ui.visuals().warn_fg_color,"Source changed or unavailable. Review the approved notes before use.");}
                egui::ScrollArea::vertical().id_salt("guidance").max_height(130.).show(ui,|ui|ui.label(&notes.notes));
                for (title,task) in [
                    ("Prepare with Writer Style","Review this passage for clarity, voice and continuity. Suggest edits without rewriting the whole passage."),
                    ("Line edit with Writer Style","Suggest line edits to this selected passage. Explain each change and preserve its narrator and meaning."),
                    ("Continue with Writer Style","Draft a short continuation of this selected passage. Preserve the viewpoint and scene tone. Keep the new prose separate."),
                ] {
                    if ui.button(title).clicked(){
                        self.style.prepare=Some((text.to_owned(),task,notes.clone(),files.check_style()));
                        ui.close();
                    }
                }
            }
        });
        if !opened {
            self.style.preview = None;
            self.style.lookup = None;
            self.style.checked = false;
        }
    }

    pub fn seed_draft(&mut self, text: String) {
        if self.draft.is_empty() {
            self.draft = text;
        }
    }
}

fn append_delta(blocks: &mut Vec<ContentBlock>, index: usize, delta: String, thinking: bool) {
    while blocks.len() <= index {
        blocks.push(ContentBlock::text(""));
    }
    match &mut blocks[index] {
        ContentBlock::Text { text } if !thinking => text.push_str(&delta),
        ContentBlock::Thinking { thinking: text, .. } if thinking => text.push_str(&delta),
        _ => {
            blocks[index] = if thinking {
                ContentBlock::Thinking {
                    thinking: delta,
                    signature: None,
                    redacted: false,
                }
            } else {
                ContentBlock::text(delta)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qt_runtime::{RunMode, Runtime, RuntimeOptions};

    #[test]
    fn only_startup_commands_hold_the_queue_until_completion() {
        let root = tempfile::tempdir().unwrap();
        let runtime = Runtime::build(RuntimeOptions {
            agent_home: Some(root.path().join("home")),
            mode: RunMode::Interactive,
            ..RuntimeOptions::new(root.path())
        })
        .unwrap();
        let mut chat = Chat::new(
            runtime.clone(),
            runtime.engine().new_conversation(None),
            Default::default(),
        );
        let (release, wait) = async_channel::bounded::<()>(1);
        chat.startup_dispatch = true;
        chat.spawn_command("/fixture", async move {
            let _ = wait.recv().await;
            "Command failed: fixture".into()
        });
        chat.startup_dispatch = false;
        chat.poll(std::task::Waker::noop(), std::task::Waker::noop());
        assert!(chat.busy());
        release.send_blocking(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while chat.busy() && std::time::Instant::now() < deadline {
            chat.poll(std::task::Waker::noop(), std::task::Waker::noop());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!chat.busy());
        assert_eq!(chat.commands.latest(), Some("Command failed: fixture"));

        let (release, wait) = async_channel::bounded::<()>(1);
        chat.spawn_command("/fixture", async move {
            let _ = wait.recv().await;
            "Interactive command finished".into()
        });
        assert!(!chat.busy());
        release.send_blocking(()).unwrap();
        drop(chat);
        runtime.shutdown(std::time::Duration::from_secs(1));
    }

    #[test]
    fn lost_admission_reply_restores_both_drafts_and_images_once() {
        let root = tempfile::tempdir().unwrap();
        let runtime = Runtime::build(RuntimeOptions {
            agent_home: Some(root.path().join("home")),
            mode: RunMode::Interactive,
            ..RuntimeOptions::new(root.path())
        })
        .unwrap();
        let mut chat = Chat::new(
            runtime.clone(),
            runtime.engine().new_conversation(None),
            Default::default(),
        );
        let image = |data: &str| ContentBlock::Image {
            data: data.into(),
            mime_type: "image/png".into(),
        };
        let (worker, events) = async_channel::bounded(2);
        chat.attach(events);
        chat.awaiting_lease = Some(("first".into(), vec![image("YQ==")]));
        chat.attachments.push(image("Yg=="));
        chat.draft = "second".into();
        drop(worker);
        assert!(chat.receiving());
        chat.poll(std::task::Waker::noop(), std::task::Waker::noop());
        chat.poll(std::task::Waker::noop(), std::task::Waker::noop());
        assert_eq!(chat.draft, "first\nsecond");
        assert_eq!(chat.attachments, [image("YQ=="), image("Yg==")]);
        assert_eq!(chat.outcome(), Some(RunOutcome::Interrupted));
        assert!(!chat.busy());
        drop(chat);
        runtime.shutdown(std::time::Duration::from_secs(1));
    }
}
