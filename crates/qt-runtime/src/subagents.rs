//! Subagent wiring: the `subagent` tool (children are `qt-cli --mode json`
//! processes), a persistent-worker coordinator per parent session and the
//! delivery of worker completions into the parent conversation.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use async_channel::Receiver;
use futures::future::BoxFuture;
use qt_core::agent::AgentEvent;
use qt_core::engine::{Conversation, Engine};
use qt_core::tools::{Tool, ToolContext, ToolOutput};
use qt_subagents::coordinator::{CoordinatorOptions, SubagentCoordinator};
use qt_subagents::runner::{ChildRunner, ProcessChildRunner};
use qt_subagents::tool::{ParentState, SubagentTool, SubagentToolOptions};
use serde_json::Value;

/// Tool and coordinator of each bound conversation, by session id.
type SessionTools = Arc<RwLock<HashMap<String, (SubagentTool, Arc<SubagentCoordinator>)>>>;

/// The `subagent` tool. Registered once with the engine; a call runs with
/// the coordinator of the conversation that makes it
/// ([`ToolContext::session_id`]), else the shown conversation's.
pub struct SubagentToolProxy {
    current: Arc<RwLock<SubagentTool>>,
    sessions: SessionTools,
}

impl Tool for SubagentToolProxy {
    fn name(&self) -> &'static str {
        "subagent"
    }
    fn description(&self) -> String {
        self.current.read().expect("subagent lock").description()
    }
    fn snippet(&self) -> &'static str {
        self.current.read().expect("subagent lock").snippet()
    }
    fn guidelines(&self) -> &'static [&'static str] {
        self.current.read().expect("subagent lock").guidelines()
    }
    fn parameters(&self) -> Value {
        self.current.read().expect("subagent lock").parameters()
    }
    fn execute(&self, args: Value, ctx: ToolContext) -> BoxFuture<'static, ToolOutput> {
        let bound = ctx.session_id.as_ref().and_then(|id| {
            self.sessions
                .read()
                .expect("subagent lock")
                .get(id)
                .map(|(tool, _)| tool.clone())
        });
        let tool = bound.unwrap_or_else(|| self.current.read().expect("subagent lock").clone());
        tool.execute(args, ctx)
    }
}

/// Receives the event stream of runs started by worker completions.
pub type RunSink = Arc<dyn Fn(Receiver<AgentEvent>) + Send + Sync>;

/// The subagent tool, its runner and a persistent-worker coordinator per
/// bound parent session (the desktop app keeps several threads alive; each
/// keeps its own workers and receives their completions).
pub struct SubagentSubsystem {
    budget: qt_subagents::LaunchBudget,
    agent_home: PathBuf,
    runner: Arc<dyn ChildRunner>,
    parent: Arc<Mutex<Option<Conversation>>>,
    current: Arc<RwLock<SubagentTool>>,
    coordinator: Mutex<Option<Arc<SubagentCoordinator>>>,
    sessions: SessionTools,
    retiring: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl SubagentSubsystem {
    /// `executable` overrides the child binary (default: discovered `qt-cli`).
    pub fn new(agent_home: PathBuf, executable: Option<PathBuf>) -> Self {
        let runner: Arc<dyn ChildRunner> = Arc::new(match executable {
            Some(exe) => ProcessChildRunner::new(exe),
            None => ProcessChildRunner::discover(),
        });
        let parent: Arc<Mutex<Option<Conversation>>> = Arc::new(Mutex::new(None));
        let budget = qt_subagents::LaunchBudget::default();
        let tool = SubagentTool::new(Self::options(&agent_home, &runner, &parent, &budget, None));
        Self {
            budget,
            agent_home,
            runner,
            parent,
            current: Arc::new(RwLock::new(tool)),
            coordinator: Mutex::new(None),
            sessions: Arc::default(),
            retiring: Mutex::new(Vec::new()),
        }
    }

    fn options(
        agent_home: &std::path::Path,
        runner: &Arc<dyn ChildRunner>,
        parent: &Arc<Mutex<Option<Conversation>>>,
        budget: &qt_subagents::LaunchBudget,
        coordinator: Option<Arc<SubagentCoordinator>>,
    ) -> SubagentToolOptions {
        let state_source = parent.clone();
        let mut options = SubagentToolOptions::new(agent_home)
            .with_runner(runner.clone())
            .with_parent_state(Arc::new(move || {
                let conversation = state_source.lock().expect("parent lock").clone();
                match conversation {
                    Some(c) => ParentState {
                        active_tools: Some(c.active_tools()),
                        model: c.model(),
                    },
                    None => ParentState::default(),
                }
            }));
        options.budget = budget.clone();
        if let Some(c) = coordinator {
            options = options.with_coordinator(c);
        }
        options
    }

    /// Shared by all direct subagent calls and persistent workers of this runtime.
    pub fn budget(&self) -> &qt_subagents::LaunchBudget {
        &self.budget
    }

    /// The tool to register with the engine.
    pub fn tool(&self) -> Arc<dyn Tool> {
        Arc::new(SubagentToolProxy {
            current: self.current.clone(),
            sessions: self.sessions.clone(),
        })
    }

    /// Resolve a reviewed desktop launch after asynchronous role discovery.
    /// A closed session must never fall through to the currently shown thread.
    pub fn reviewed_tool(
        &self,
        conversation: &Conversation,
        session: &str,
    ) -> Option<SubagentTool> {
        if conversation.session_id() != session
            || !conversation
                .active_tools()
                .iter()
                .any(|name| name == "subagent")
            || conversation.engine().tools().get("subagent").is_none()
        {
            return None;
        }
        let (tool, _) = self
            .sessions
            .read()
            .expect("subagent lock")
            .get(session)
            .cloned()?;
        let state = tool.options().parent.as_ref()?();
        state
            .active_tools?
            .iter()
            .any(|name| name == "subagent")
            .then_some(tool)
    }

    /// The tool bound to the active conversation's coordinator.
    pub fn current_tool(&self) -> SubagentTool {
        self.current.read().expect("subagent lock").clone()
    }

    pub fn runner(&self) -> &Arc<dyn ChildRunner> {
        &self.runner
    }

    /// The coordinator of the bound conversation.
    pub fn coordinator(&self) -> Option<Arc<SubagentCoordinator>> {
        self.coordinator.lock().expect("coordinator lock").clone()
    }

    /// Bind to `conversation` (the shown one): open the coordinator of its
    /// session, or reuse it when the session was bound before, and, when
    /// `delivery` is given, deliver worker completions into the
    /// conversation as follow-ups (runs they start go to the sink).
    /// Coordinators of other bound sessions keep running until
    /// [`Self::release`].
    pub fn bind(&self, engine: &Engine, conversation: &Conversation, delivery: Option<RunSink>) {
        *self.parent.lock().expect("parent lock") = Some(conversation.clone());
        let session_id = conversation.session_id();
        let existing = self
            .sessions
            .read()
            .expect("subagent lock")
            .get(&session_id)
            .cloned();
        let (tool, coordinator) = match existing {
            Some(bound) => bound,
            None => {
                let mut options = CoordinatorOptions::new_in(
                    &self.agent_home,
                    session_id.clone(),
                    engine.runtime_handle(),
                );
                options.concurrency = options.concurrency.max(1);
                let coordinator = Arc::new(SubagentCoordinator::open_with_budget(
                    options,
                    self.runner.clone(),
                    self.budget.clone(),
                ));
                if delivery.is_none() {
                    let snapshot_source = conversation.clone();
                    coordinator
                        .set_context_snapshot(Arc::new(move || snapshot_source.agent_messages()));
                }
                let parent = Arc::new(Mutex::new(Some(conversation.clone())));
                let tool = SubagentTool::new(Self::options(
                    &self.agent_home,
                    &self.runner,
                    &parent,
                    &self.budget,
                    Some(coordinator.clone()),
                ));
                self.sessions
                    .write()
                    .expect("subagent lock")
                    .insert(session_id, (tool.clone(), coordinator.clone()));
                (tool, coordinator)
            }
        };
        if let Some(sink) = delivery {
            qt_subagents::attach_conversation(&coordinator, conversation, sink);
        }
        *self.current.write().expect("subagent lock") = tool;
        *self.coordinator.lock().expect("coordinator lock") = Some(coordinator);
    }

    /// Whether any thread has a worker running or scheduled.
    pub fn has_active_workers(&self) -> bool {
        self.sessions
            .read()
            .expect("subagent lock")
            .values()
            .any(|(_, coordinator)| coordinator.has_active_workers())
    }

    /// The persistent workers of thread `session_id` (empty when the
    /// thread has no coordinator).
    pub fn workers(&self, session_id: &str) -> Vec<qt_subagents::WorkerSummary> {
        self.sessions
            .read()
            .expect("subagent lock")
            .get(session_id)
            .map(|(_, coordinator)| coordinator.workers())
            .unwrap_or_default()
    }

    pub fn has_workers(&self, session_id: &str) -> bool {
        self.sessions
            .read()
            .expect("subagent lock")
            .get(session_id)
            .is_some_and(|(_, coordinator)| coordinator.has_workers())
    }

    pub fn session_has_active_workers(&self, session_id: &str) -> bool {
        self.sessions
            .read()
            .expect("subagent lock")
            .get(session_id)
            .is_some_and(|(_, coordinator)| coordinator.has_active_workers())
    }

    /// Stop the workers of `session_id` (a conversation that ended) unless
    /// it is the shown one.
    pub fn release(&self, engine: &Engine, session_id: &str) {
        let shown = self
            .coordinator
            .lock()
            .expect("coordinator lock")
            .as_ref()
            .is_some_and(|c| c.parent_session_id() == session_id);
        if shown {
            return;
        }
        let mut retiring = self.retiring.lock().expect("subagent shutdown lock");
        let removed = self
            .sessions
            .write()
            .expect("subagent lock")
            .remove(session_id);
        if let Some((_, coordinator)) = removed {
            retiring.retain(|task| !task.is_finished());
            retiring.push(engine.spawn(async move { coordinator.shutdown().await }));
        }
    }

    /// Stop every worker of the bound coordinator.
    pub async fn shutdown(&self) {
        self.parent.lock().expect("parent lock").take();
        *self.current.write().expect("subagent lock") = SubagentTool::new(Self::options(
            &self.agent_home,
            &self.runner,
            &self.parent,
            &self.budget,
            None,
        ));
        self.coordinator.lock().expect("coordinator lock").take();
        let all: Vec<Arc<SubagentCoordinator>> = self
            .sessions
            .write()
            .expect("subagent lock")
            .drain()
            .map(|(_, (_, c))| c)
            .collect();
        for c in all {
            c.shutdown().await;
        }
        let retiring = std::mem::take(&mut *self.retiring.lock().expect("subagent shutdown lock"));
        for task in retiring {
            let _ = task.await;
        }
    }
}
