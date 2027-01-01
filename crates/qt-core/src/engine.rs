//! Front-end facade: owns the async runtime, configuration and conversations.
//!
//! All network and tool work runs on the engine's own Tokio runtime, so a
//! front end on any executor (GPUI's, or plain blocking code) can call into
//! it. Results come back through `async_channel` receivers and Tokio join
//! handles, both of which can be awaited from any executor.
//!
//! A [`Conversation`] drives one session: it runs the agent loop and wraps
//! it with auto-retry, auto-compaction (threshold and overflow recovery),
//! steering / follow-up queues, deferred runtime changes and goal
//! continuation, following Pi's `AgentSession`.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use async_channel::Receiver;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

mod activity;
mod workflow;
use crate::activity::RunOutcome;
use crate::agent::{AgentEvent, AgentParams, Emitter, LoopCallbacks, LoopOutcome, run_loop};
use crate::config::{AgentHome, AuthStore, Settings};
use crate::harness::compaction::{
    self, CompactionResult, Summarizer, SummaryError, calculate_context_tokens,
    estimate_context_tokens, prepare_compaction, should_compact,
};
use crate::harness::goals::{
    self, GOAL_CONTINUATION_TYPE, GOAL_ENTRY_TYPE, Goal, GoalCell, GoalCommandOutput, GoalSlot,
    UpdateGoalTool,
};
use crate::harness::hooks::{
    BeforeAgentStartEvent, BeforeCompactEvent, CompactionReason, Hooks, InputOutcome, InputSource,
    InstructionsLoadedEvent, ModelSelectEvent, ProviderResponseEvent, ResourcesDiscoverEvent,
    SessionBeforeForkEvent, SessionBeforeSwitchEvent, SessionBeforeTreeEvent, SessionEvent,
    SessionStartReason, ThinkingLevelSelectEvent, UserBashEvent,
};
use crate::harness::overflow::{is_context_overflow, is_retryable_error};
use crate::harness::queue::{MessageQueues, QueueSnapshot};
use crate::harness::settings::{self as hsettings, HarnessSettings, QueueMode};
use crate::harness::stats::{self, ContextUsage, SessionStats};
use crate::history::PromptHistoryStore;
use crate::message::{
    AgentMessage, AssistantMessage, BashExecutionMessage, ContentBlock, CustomMessage, Message,
    StopReason, Usage, UserContent, now_millis,
};
use crate::migrations::StartupMigrationResult;
use crate::model_scope::{ScopeResolution, resolve_model_scope};
use crate::policy::WorkspacePolicy;
use crate::prompt::{
    ContextFile, PromptInputs, RuntimeMetadata, ToolPolicy, build_prompt, discover_context_files,
};
use crate::provider::{
    self, ModelInfo, ModelRef, ProviderBackend, ProviderBackends, ProviderConfig, ThinkingLevel,
};
use crate::resources::{ResourceOptions, ResourceSnapshot, load_resources};
use crate::session::{
    self, CompactionEntry, EntryKind, Session, SessionCwdIssue, SessionEntry, SessionSummary,
    SessionTree,
};
use crate::settings_layers::LayeredSettings;
use crate::slash::{SlashCommand, SlashCommandRegistry};
use crate::ssh::{SshProject, SshWorkspace};
use crate::tools::{
    BashOptions, ImageOptions, MutationPolicy, MutationQueue, OutputGuardOptions, Tool,
    ToolEnvironment, ToolOutput, ToolRegistry, ToolSelection, WebOptions,
};

/// `customType` of the session entry recording the active tool set.
pub const TOOLS_CONFIG_ENTRY_TYPE: &str = "tools-config";

const OVERFLOW_RECOVERY_FAILED: &str = "Context overflow recovery failed after one compact-and-retry attempt. Try reducing context or switching to a larger-context model.";

/// How many times a turn that hit the output limit with nothing visible
/// (the model spent the whole budget on reasoning) is continued before the
/// run gives up and warns.
const MAX_LENGTH_CONTINUATIONS: u32 = 2;

/// Displayed when continuation cannot recover a reasoning-only response.
pub const REASONING_LIMIT_WARNING: &str = "The model hit the output token limit while reasoning and produced no answer. \
     Raise `maxOutputTokens` in settings or lower the thinking level.";

/// `customType` of the hidden turn appended to continue an empty
/// output-limited response.
const LENGTH_CONTINUATION_TYPE: &str = "length-continuation";

const LENGTH_CONTINUATION_PROMPT: &str = "You hit the output token limit before producing a visible answer or tool call (the reasoning used the whole budget). Continue from where you stopped; keep reasoning brief and give the answer or make the tool call now.";

/// A provider of tools that can change while the engine runs (MCP proxies
/// after a reconnect, extension tools after a reload). Queried every time
/// the tool set is assembled.
pub trait ToolSource: Send + Sync {
    fn tools(&self) -> Vec<Arc<dyn Tool>>;
}

impl<F> ToolSource for F
where
    F: Fn() -> Vec<Arc<dyn Tool>> + Send + Sync,
{
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self()
    }
}

/// A project-specific assistant can replace the coding defaults and restrict
/// the model to a dedicated set of tools, including after project creation.
#[derive(Clone)]
pub struct WorkspaceProfile {
    pub system: &'static str,
    pub summary: &'static str,
    pub tools: ToolRegistry,
}

// Process order only. Each desktop compares revisions within one agent home.
static SETTINGS_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

static AUTH_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct EngineInner {
    auth_revision: std::sync::atomic::AtomicU64,
    settings_revision: std::sync::atomic::AtomicU64,
    settings_reload: Mutex<()>,
    cloud_request_filter: RwLock<Option<provider::RequestFilter>>,
    profile: RwLock<Option<WorkspaceProfile>>,
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    home: AgentHome,
    cwd: PathBuf,
    settings: RwLock<LayeredSettings>,
    auth: RwLock<AuthStore>,
    /// Built-in tools (created once so per-tool state such as the read
    /// guard is shared by every run).
    builtin_tools: ToolRegistry,
    extra_tools: RwLock<Vec<Arc<dyn Tool>>>,
    tool_sources: RwLock<Vec<Arc<dyn ToolSource>>>,
    selection: ToolSelection,
    backends: ProviderBackends,
    hooks: Hooks,
    resource_options: ResourceOptions,
    no_context_files: bool,
    resources: RwLock<Arc<ResourceSnapshot>>,
    policy: RwLock<Arc<WorkspacePolicy>>,
    offline: bool,
    mutation_policy: MutationPolicy,
    mutation_queue: Arc<MutationQueue>,
    reviews: crate::decisions::Reviews,
    bash_env: Vec<(String, Option<String>)>,
    web: WebOptions,
    output_guard: OutputGuardOptions,
    ssh_workspace: RwLock<Option<Arc<SshWorkspace>>>,
    changelog: Option<String>,
    extension_commands: RwLock<Vec<SlashCommand>>,
    diagnostics: RwLock<Vec<String>>,
    migrations: StartupMigrationResult,
    session_dir_override: RwLock<Option<PathBuf>>,
    ephemeral_sessions: bool,
    desktop_activity: bool,
    activity_slots: Arc<tokio::sync::Semaphore>,
    model_info: Arc<RwLock<HashMap<ModelRef, ModelInfo>>>,
    catalog_refresh: provider::refresh::Schedule,
    extensions: RwLock<Vec<ExtensionInfo>>,
    memory_context: RwLock<Option<MemoryContextFn>>,
    last_request: Arc<RwLock<Option<Value>>>,
    /// `resources_discover` has run once (later loads use reason `reload`).
    resources_loaded: std::sync::atomic::AtomicBool,
}

/// Models per provider id, or that provider's discovery error.
pub type ModelListing = Vec<(String, Result<Vec<ModelInfo>, String>)>;

/// Configuration for [`Engine`], filled in by a composition root (the GUI,
/// the CLI) from flags and registered subsystems.
pub struct EngineBuilder {
    home: AgentHome,
    cwd: PathBuf,
    builtin_tools: Option<ToolRegistry>,
    extra_tools: Vec<Arc<dyn Tool>>,
    tool_sources: Vec<Arc<dyn ToolSource>>,
    selection: ToolSelection,
    backends: ProviderBackends,
    hooks: Option<Hooks>,
    resources: ResourceOptions,
    no_context_files: bool,
    offline: bool,
    session_dir: Option<PathBuf>,
    ephemeral_sessions: bool,
    desktop_activity: bool,
    mutation_policy: MutationPolicy,
    bash_env: Vec<(String, Option<String>)>,
    web: Option<WebOptions>,
    output_guard: OutputGuardOptions,
    changelog: Option<String>,
    migrations: bool,
    http: Option<reqwest::Client>,
    ssh_workspace: Option<Arc<SshWorkspace>>,
}

impl EngineBuilder {
    pub fn new(home: AgentHome, cwd: impl Into<PathBuf>) -> Self {
        Self {
            home,
            cwd: cwd.into(),
            builtin_tools: None,
            extra_tools: Vec::new(),
            tool_sources: Vec::new(),
            selection: ToolSelection::default(),
            backends: ProviderBackends::new(),
            hooks: None,
            resources: ResourceOptions::default(),
            no_context_files: false,
            offline: false,
            session_dir: None,
            ephemeral_sessions: false,
            desktop_activity: false,
            mutation_policy: MutationPolicy::Execute,
            bash_env: Vec::new(),
            web: None,
            output_guard: OutputGuardOptions::default(),
            changelog: None,
            migrations: false,
            http: None,
            ssh_workspace: None,
        }
    }

    /// Replace the built-in tool set (default: [`ToolRegistry::builtin`]).
    pub fn builtin_tools(mut self, tools: ToolRegistry) -> Self {
        self.builtin_tools = Some(tools);
        self
    }

    /// Register an additional tool (index, memory, subagent, extension...).
    pub fn tool(mut self, tool: Arc<dyn Tool>) -> Self {
        self.extra_tools.push(tool);
        self
    }

    pub fn tools(mut self, tools: impl IntoIterator<Item = Arc<dyn Tool>>) -> Self {
        self.extra_tools.extend(tools);
        self
    }

    /// Register a dynamic tool source (MCP proxies that change on reconnect).
    pub fn tool_source(mut self, source: Arc<dyn ToolSource>) -> Self {
        self.tool_sources.push(source);
        self
    }

    /// `--tools`, `--no-tools`, `--no-builtin-tools` (offline is set with
    /// [`Self::offline`]).
    pub fn tool_selection(mut self, selection: ToolSelection) -> Self {
        self.selection = selection;
        self
    }

    /// Register a provider backend (llama.cpp, extension providers).
    pub fn provider_backend(mut self, backend: Arc<dyn ProviderBackend>) -> Self {
        self.backends.push(backend);
        self
    }

    /// Share a hook registry (extensions, memory) with the engine.
    pub fn hooks(mut self, hooks: Hooks) -> Self {
        self.hooks = Some(hooks);
        self
    }

    /// `--system-prompt`, `--append-system-prompt`, `--skill`,
    /// `--prompt-template`, `--theme`, `--no-skills`, `--no-prompt-templates`,
    /// `--no-themes`. `cwd` and `workspace_root` are filled in by the engine.
    pub fn resource_options(mut self, options: ResourceOptions) -> Self {
        self.resources = options;
        self
    }

    /// `--no-context-files`: no AGENTS.md / CLAUDE.md in the system prompt.
    pub fn no_context_files(mut self, value: bool) -> Self {
        self.no_context_files = value;
        self
    }

    /// `--offline`: web tools are removed and model refreshes are skipped.
    pub fn offline(mut self, value: bool) -> Self {
        self.offline = value;
        self
    }

    /// `--session-dir`.
    pub fn session_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.session_dir = dir;
        self
    }

    /// `--no-session`: new conversations are never written to disk.
    pub fn ephemeral_sessions(mut self, value: bool) -> Self {
        self.ephemeral_sessions = value;
        self
    }

    /// Journal desktop work before dispatch. CLI and server hosts opt out.
    pub fn desktop_activity(mut self, enabled: bool) -> Self {
        self.desktop_activity = enabled;
        self
    }

    /// Queue mutating tool calls for approval instead of running them.
    pub fn mutation_policy(mut self, policy: MutationPolicy) -> Self {
        self.mutation_policy = policy;
        self
    }

    /// Extra environment for model and user bash commands (`None` removes).
    pub fn bash_env(mut self, env: Vec<(String, Option<String>)>) -> Self {
        self.bash_env = env;
        self
    }

    /// Web tool options (search endpoint, private-network access for tests).
    pub fn web_options(mut self, options: WebOptions) -> Self {
        self.web = Some(options);
        self
    }

    pub fn output_guard(mut self, options: OutputGuardOptions) -> Self {
        self.output_guard = options;
        self
    }

    /// Changelog markdown shown by `/changelog` (latest `## ` section).
    pub fn changelog(mut self, markdown: impl Into<String>) -> Self {
        self.changelog = Some(markdown.into());
        self
    }

    /// Run the archived startup migrations before loading settings.
    pub fn startup_migrations(mut self, value: bool) -> Self {
        self.migrations = value;
        self
    }

    /// Use an existing HTTP client.
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client);
        self
    }

    /// Route workspace tools through this persistent remote project. The
    /// builder's cwd remains the local project identity for sessions.
    pub fn ssh_workspace(mut self, workspace: Arc<SshWorkspace>) -> Self {
        self.ssh_workspace = Some(workspace);
        self
    }

    pub fn build(self) -> Result<Engine> {
        let cwd = self.cwd.canonicalize().unwrap_or(self.cwd);
        if self.ssh_workspace.is_none()
            && crate::projects::ProjectStore::new(&self.home).is_ssh_state_path(&cwd)
        {
            bail!("Open this workspace as an SSH project");
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("qt-core")
            .enable_all()
            .build()
            .context("starting async runtime")?;
        let http = match self.http {
            Some(client) => client,
            None => reqwest::Client::builder()
                .user_agent(concat!("qt/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(std::time::Duration::from_secs(20))
                .build()
                .context("building HTTP client")?,
        };
        let migrations = if self.migrations {
            crate::migrations::run_startup_migrations(&cwd, &self.home)
        } else {
            StartupMigrationResult::default()
        };
        let auth_revision = AUTH_REVISION.load(std::sync::atomic::Ordering::Acquire);
        let auth = AuthStore::load(&self.home).unwrap_or_default();
        let mut selection = self.selection;
        selection.offline |= self.offline;
        let mut web = self.web.unwrap_or_default();
        web.offline |= self.offline;
        let mut resource_options = self.resources;
        resource_options.cwd = cwd.clone();
        let builtin_tools = if self.ssh_workspace.is_some() {
            ToolRegistry::coding()
        } else {
            self.builtin_tools.unwrap_or_else(ToolRegistry::builtin)
        };
        let hooks = self.hooks.unwrap_or_default();
        let last_request: Arc<RwLock<Option<Value>>> = Arc::new(RwLock::new(None));
        let slot = last_request.clone();
        hooks.add_after_provider_response(Arc::new(move |event: &ProviderResponseEvent| {
            *slot.write().expect("request lock") = Some(request_json(&event.request));
        }));
        let mutation_queue = Arc::new(MutationQueue::new());
        if self.mutation_policy == MutationPolicy::Queue
            && !self.ephemeral_sessions
            && self.ssh_workspace.is_none()
        {
            let project = crate::projects::ProjectStore::new(&self.home).identity(&cwd)?;
            anyhow::ensure!(
                project
                    .strip_prefix("project-")
                    .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
                "Invalid project identity"
            );
            mutation_queue.set_checkpoint_root(
                self.home
                    .root()
                    .join("activity/checkpoints")
                    .join(project)
                    .join(format!("{:032x}", rand::random::<u128>())),
            );
        }
        let engine = Engine {
            inner: Arc::new(EngineInner {
                runtime,
                http,
                settings: RwLock::new(LayeredSettings::default()),
                settings_revision: Default::default(),
                settings_reload: Mutex::new(()),
                cloud_request_filter: RwLock::default(),
                auth: RwLock::new(auth),
                auth_revision: auth_revision.into(),
                builtin_tools,
                extra_tools: RwLock::new(self.extra_tools),
                profile: RwLock::new(None),
                tool_sources: RwLock::new(self.tool_sources),
                selection,
                backends: self.backends,
                hooks,
                resource_options,
                no_context_files: self.no_context_files,
                resources: RwLock::new(Arc::new(ResourceSnapshot::default())),
                policy: RwLock::new(Arc::new(WorkspacePolicy::confined(&cwd))),
                offline: self.offline,
                mutation_policy: self.mutation_policy,
                mutation_queue,
                reviews: Default::default(),
                bash_env: self.bash_env,
                web,
                output_guard: self.output_guard,
                ssh_workspace: RwLock::new(self.ssh_workspace),
                changelog: self.changelog,
                extension_commands: RwLock::new(Vec::new()),
                diagnostics: RwLock::new(Vec::new()),
                migrations,
                session_dir_override: RwLock::new(self.session_dir),
                ephemeral_sessions: self.ephemeral_sessions,
                desktop_activity: self.desktop_activity,
                activity_slots: Arc::new(tokio::sync::Semaphore::new(8)),
                model_info: Arc::default(),
                catalog_refresh: Default::default(),
                extensions: RwLock::new(Vec::new()),
                memory_context: RwLock::new(None),
                last_request: last_request.clone(),
                resources_loaded: std::sync::atomic::AtomicBool::new(false),
                home: self.home,
                cwd,
            }),
        };
        engine.reload_settings();
        engine.reload_resources();
        Ok(engine)
    }
}

/// Shared, cheaply cloneable engine handle.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<EngineInner>,
}

/// A reference for callbacks owned by the engine or its subsystems.
#[derive(Clone)]
pub struct WeakEngine(Weak<EngineInner>);

impl WeakEngine {
    pub fn upgrade(&self) -> Option<Engine> {
        self.0.upgrade().map(|inner| Engine { inner })
    }
}

impl Engine {
    pub fn downgrade(&self) -> WeakEngine {
        WeakEngine(Arc::downgrade(&self.inner))
    }

    /// An engine with default options (all built-in tools, settings and
    /// resources from `home` and `cwd`).
    pub fn new(home: AgentHome, cwd: impl Into<PathBuf>) -> Result<Self> {
        EngineBuilder::new(home, cwd).build()
    }

    pub fn builder(home: AgentHome, cwd: impl Into<PathBuf>) -> EngineBuilder {
        EngineBuilder::new(home, cwd)
    }

    pub fn home(&self) -> &AgentHome {
        &self.inner.home
    }
    pub fn cwd(&self) -> &Path {
        &self.inner.cwd
    }

    /// Open the project workflow store on the engine's blocking pool.
    pub fn open_workflow_store(&self) -> JoinHandle<Result<crate::workflow::WorkflowStore>> {
        let home = self.home().clone();
        let project = self.cwd().to_path_buf();
        self.inner
            .runtime
            .spawn_blocking(move || crate::workflow::WorkflowStore::open(&home, &project))
    }

    /// The persistent remote workspace, when this engine is operating an SSH
    /// project. The local cwd remains the session identity.
    pub fn ssh_workspace(&self) -> Option<Arc<SshWorkspace>> {
        self.inner
            .ssh_workspace
            .read()
            .expect("SSH workspace lock")
            .clone()
    }

    pub fn is_ssh_project(&self) -> bool {
        self.inner
            .ssh_workspace
            .read()
            .expect("SSH workspace lock")
            .is_some()
    }

    /// Replace a project's configuration while keeping its engine and thread state.
    pub fn update_ssh_project(&self, project: SshProject) -> Result<()> {
        project.validate()?;
        let mut slot = self
            .inner
            .ssh_workspace
            .write()
            .expect("SSH workspace lock");
        let current = slot.as_ref().context("This project has no SSH workspace")?;
        if current.project != project {
            self.check_ssh_target_change()?;
            *slot = Some(Arc::new(SshWorkspace::new(project)));
            drop(slot);
            self.start_ssh_worker();
        }
        Ok(())
    }

    /// Start the optional host-side worker without blocking the caller.
    pub fn start_ssh_worker(&self) {
        if let Some(workspace) = self.ssh_workspace() {
            drop(self.spawn(async move {
                if let Err(error) = workspace.prepare_worker().await {
                    tracing::debug!("Could not start the remote qt worker: {error:#}");
                }
            }));
        }
    }

    pub fn check_ssh_target_change(&self) -> Result<()> {
        if self.inner.mutation_queue.has_unfinished() {
            bail!("Resolve pending mutations before changing the SSH target");
        }
        Ok(())
    }
    /// The hook registry shared by all conversations.
    pub fn hooks(&self) -> &Hooks {
        &self.inner.hooks
    }
    /// The HTTP client used for providers and discovery.
    pub fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }
    /// `--offline`.
    pub fn is_offline(&self) -> bool {
        self.inner.offline
    }
    /// What the startup migrations changed (empty unless requested).
    pub fn migration_result(&self) -> &StartupMigrationResult {
        &self.inner.migrations
    }
    /// The changelog markdown given to the builder.
    pub fn changelog(&self) -> Option<&str> {
        self.inner.changelog.as_deref()
    }
    /// Registered provider backends.
    pub fn provider_backends(&self) -> &ProviderBackends {
        &self.inner.backends
    }
    /// The tool selection in effect (`--tools`, `--no-tools`, ...).
    pub fn tool_selection(&self) -> &ToolSelection {
        &self.inner.selection
    }

    pub fn set_workspace_profile(&self, profile: WorkspaceProfile) {
        *self.inner.profile.write().expect("profile lock") = Some(profile);
    }

    /// Restore the standard coding prompt and tool set for this workspace.
    ///
    /// Conversations resolve the profile when constructing each request, so
    /// this also takes effect for existing conversations on their next turn.
    pub fn clear_workspace_profile(&self) {
        *self.inner.profile.write().expect("profile lock") = None;
    }

    pub fn workspace_profile(&self) -> Option<WorkspaceProfile> {
        self.inner.profile.read().expect("profile lock").clone()
    }

    /// Every tool available to conversations: built-ins, registered tools
    /// and dynamic sources, filtered by the tool selection. Later
    /// registrations replace earlier tools of the same name.
    pub fn tools(&self) -> ToolRegistry {
        let selection = &self.inner.selection;
        if selection.no_tools {
            return ToolRegistry::empty();
        }
        if self.is_ssh_project() {
            if selection.no_builtin_tools {
                return ToolRegistry::empty();
            }
            let mut registry = self.inner.builtin_tools.clone();
            if let Some(workspace) = self.ssh_workspace() {
                // `prepare_worker` runs before the first parameter build. If
                // the host has no compatible qt, this is simply an empty set
                // and the direct SSH tools above remain available.
                registry = registry.with_worker(workspace);
            }
            registry.retain(|name| selection.admits(name));
            return registry;
        }
        if let Some(mut profile) = self.workspace_profile() {
            profile.tools.retain(|name| {
                selection.admits(name)
                    && !(selection.offline && crate::tools::WEB_TOOL_NAMES.contains(&name))
            });
            return profile.tools;
        }
        let mut registry = if selection.no_builtin_tools {
            ToolRegistry::empty()
        } else {
            self.inner.builtin_tools.clone()
        };
        for tool in self.inner.extra_tools.read().expect("tools lock").iter() {
            registry = registry.with(tool.clone());
        }
        let sources = self.inner.tool_sources.read().expect("tools lock").clone();
        for source in sources {
            for tool in source.tools() {
                registry = registry.with(tool);
            }
        }
        registry.retain(|name| {
            selection.admits(name)
                && !(selection.offline && crate::tools::WEB_TOOL_NAMES.contains(&name))
        });
        registry
    }

    /// Register a tool after construction (replaces a tool of the same name).
    pub fn add_tool(&self, tool: Arc<dyn Tool>) {
        let mut tools = self.inner.extra_tools.write().expect("tools lock");
        tools.retain(|t| t.name() != tool.name());
        tools.push(tool);
    }

    /// Remove registered tools whose name satisfies `remove`.
    pub fn remove_tools(&self, mut remove: impl FnMut(&str) -> bool) {
        self.inner
            .extra_tools
            .write()
            .expect("tools lock")
            .retain(|t| !remove(t.name()));
    }

    /// Register a dynamic tool source after construction.
    pub fn add_tool_source(&self, source: Arc<dyn ToolSource>) {
        self.inner
            .tool_sources
            .write()
            .expect("tools lock")
            .push(source);
    }

    /// Run `future` on the engine runtime; the handle can be awaited anywhere.
    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.inner.runtime.spawn(future)
    }

    /// Block the current (non-async) thread on `future`.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.inner.runtime.block_on(future)
    }

    // ----- settings ----------------------------------------------------------

    /// Effective settings: global with the project layer merged on top.
    pub fn settings(&self) -> Settings {
        self.inner
            .settings
            .read()
            .expect("settings lock")
            .effective()
    }

    /// The global settings layer (what [`Self::update_settings`] edits).
    pub fn global_settings(&self) -> Settings {
        self.inner
            .settings
            .read()
            .expect("settings lock")
            .global
            .clone()
    }

    /// The raw project settings layer (`<workspace>/.pi/settings.*`), empty
    /// without a project file.
    pub fn project_settings_layer(&self) -> serde_json::Map<String, Value> {
        self.inner
            .settings
            .read()
            .expect("settings lock")
            .project
            .clone()
    }

    /// A handle to the engine runtime (for services that spawn their own
    /// tasks, such as persistent subagent workers).
    pub fn runtime_handle(&self) -> tokio::runtime::Handle {
        self.inner.runtime.handle().clone()
    }

    /// The project settings file in use, if any.
    pub fn project_settings_path(&self) -> Option<PathBuf> {
        self.inner
            .settings
            .read()
            .expect("settings lock")
            .project_path
            .clone()
    }

    /// Projects share one home, but each engine caches its own settings.
    /// Serialize desktop writers and apply a change to the latest disk layer.
    pub fn update_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        self.try_update_settings(|latest| {
            change(latest);
            Ok(())
        })
    }

    /// Recheck a settings draft against the latest values under the writer lock.
    /// A rejected change leaves both disk and the revision counter untouched.
    pub fn try_update_settings(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<()>,
    ) -> Result<()> {
        std::fs::create_dir_all(self.home().root())?;
        let writer = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.home().root().join("settings.json.lock"))?;
        writer.lock()?;
        let mut latest = Settings::load(&self.inner.home)?;
        change(&mut latest)?;
        latest.save(&self.inner.home)?;
        SETTINGS_REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
        // Revalidate project restrictions when a global permission changes.
        self.reload_settings();
        Ok(())
    }

    /// Last observed settings write in this process. Compare only among
    /// engines sharing a home, to refresh cached policy without per-frame I/O.
    pub fn settings_revision(&self) -> u64 {
        self.inner
            .settings_revision
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Re-read global and project settings and the workspace policy.
    pub fn reload_settings(&self) {
        let _guard = self
            .inner
            .settings_reload
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let revision = SETTINGS_REVISION.load(std::sync::atomic::Ordering::Acquire);
        let layered = if self.is_ssh_project() {
            LayeredSettings::load_global(&self.inner.home)
        } else {
            LayeredSettings::load(&self.inner.home, &self.inner.cwd)
        };
        *self.inner.settings.write().expect("settings lock") = layered;
        self.refresh_policy();
        self.inner
            .settings_revision
            .store(revision, std::sync::atomic::Ordering::Release);
    }

    fn refresh_policy(&self) {
        let (global, project, project_path, mut diagnostics) = {
            let layered = self.inner.settings.read().expect("settings lock");
            (
                layered.global.raw().clone(),
                layered.project.clone(),
                layered.project_path.clone(),
                layered.diagnostics.clone(),
            )
        };
        let policy = if self.is_ssh_project() {
            WorkspacePolicy::confined(&self.inner.cwd)
        } else {
            match WorkspacePolicy::from_settings(
                &self.inner.cwd,
                &global,
                (!project.is_empty()).then_some(&project),
            ) {
                Ok(policy) => policy,
                Err(e) => {
                    let file = project_path
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| self.inner.home.settings_path().display().to_string());
                    diagnostics.push(format!("invalid settings in {file}: {e}"));
                    WorkspacePolicy::confined(&self.inner.cwd)
                }
            }
        };
        *self.inner.policy.write().expect("policy lock") = Arc::new(policy);
        *self.inner.diagnostics.write().expect("diagnostics lock") = diagnostics;
    }

    /// Settings and policy problems found while loading (project settings
    /// that broaden the global policy, unreadable files).
    pub fn settings_diagnostics(&self) -> Vec<String> {
        self.inner
            .diagnostics
            .read()
            .expect("diagnostics lock")
            .clone()
    }

    pub fn harness_settings(&self) -> HarnessSettings {
        HarnessSettings::from_settings(&self.settings())
    }

    /// Toggle auto-compaction (`compaction.enabled`).
    pub fn set_auto_compaction(&self, enabled: bool) -> Result<()> {
        self.update_settings(|s| hsettings::set_compaction_enabled(s, enabled))
    }

    /// Toggle auto-retry (`retry.enabled`).
    pub fn set_auto_retry(&self, enabled: bool) -> Result<()> {
        self.update_settings(|s| hsettings::set_retry_enabled(s, enabled))
    }

    // ----- tool runtime ------------------------------------------------------

    /// The workspace path policy from `workspaceRoot` /
    /// `allowExternalFilesystemAccess` (global, narrowed by the project).
    pub fn workspace_policy(&self) -> Arc<WorkspacePolicy> {
        self.inner.policy.read().expect("policy lock").clone()
    }

    pub fn mutation_policy(&self) -> MutationPolicy {
        self.inner.mutation_policy
    }

    /// Identifies stale local activity snapshots even after the originating
    /// lease has closed. Display provenance does not authorize a mutation.
    pub fn issued_decision(&self, owner: &crate::decisions::DecisionOwner) -> bool {
        self.inner.reviews.issued(owner)
    }

    pub(crate) fn reviews(&self) -> &crate::decisions::Reviews {
        &self.inner.reviews
    }

    /// Pending mutations when the policy is [`MutationPolicy::Queue`].
    pub fn mutation_queue(&self) -> &Arc<MutationQueue> {
        &self.inner.mutation_queue
    }

    /// Bash options from `shellPath`, `shellCommandPrefix` and the builder
    /// environment.
    pub fn bash_options(&self) -> BashOptions {
        let settings = self.settings();
        BashOptions {
            command_prefix: settings.shell_command_prefix(),
            env: self.inner.bash_env.clone(),
            shell_path: settings.shell_path().map(PathBuf::from),
        }
    }

    /// Tool configuration for a run against a model that does (`Some(true)`)
    /// or does not support images.
    pub fn tool_environment(&self, model_supports_images: Option<bool>) -> ToolEnvironment {
        let settings = self.settings();
        let auto_resize = settings.image_auto_resize();
        ToolEnvironment {
            policy: self.workspace_policy(),
            mutation_policy: self.inner.mutation_policy,
            mutation_queue: Some(self.inner.mutation_queue.clone()),
            output_guard: self.inner.output_guard,
            bash: self.bash_options(),
            images: ImageOptions {
                auto_resize,
                resize: auto_resize.then(crate::images::resize_hook),
                model_supports_images,
            },
            web: self.inner.web.clone(),
            ssh_workspace: self.ssh_workspace(),
        }
    }

    /// Execute a queued mutation the user approved; the result is not
    /// added to any conversation.
    pub fn execute_approved_mutation(&self, id: &str) -> Result<JoinHandle<ToolOutput>> {
        self.approve_for_session(id, None, None)
    }

    fn approve_for_session(
        &self,
        id: &str,
        session: Option<&str>,
        approval: Option<Arc<crate::decisions::Approval>>,
    ) -> Result<JoinHandle<ToolOutput>> {
        anyhow::ensure!(
            self.mutation_policy() == MutationPolicy::Queue,
            "Mutation review is disabled"
        );
        if self.is_ssh_project()
            && self
                .mutation_queue()
                .find(id)
                .is_some_and(|m| m.kind != crate::tools::MutationKind::Command)
        {
            bail!(
                "Remote file approvals require revision evidence. Reject this request and inspect the remote file."
            );
        }
        if let Some(owner) = self.mutation_queue().session(id) {
            anyhow::ensure!(
                Some(owner.as_str()) == session,
                "Open the requesting thread to approve this change"
            );
        }
        let mutation = self
            .inner
            .mutation_queue
            .approve_for_session(id, session, approval.is_some())
            .with_context(|| format!("unknown mutation: {id}"))?;
        let registry = self.tools();
        let mut ctx = self
            .tool_environment(None)
            .context(self.inner.cwd.clone())
            .with_session(session);
        ctx.mutations.review = approval;
        let engine = self.clone();
        Ok(self.spawn(async move {
            let output = registry.execute_approved(&mutation, ctx).await;
            let reversible = !output.is_error && engine.mutation_queue().can_undo(&mutation.id);
            if let Err(error) = engine.inner.reviews.resolve(&mutation.id, reversible) {
                return ToolOutput::error(format!(
                    "{} · Could not update decision history: {error:#}",
                    output.text_content()
                ));
            }
            output
        }))
    }

    /// Whether `model` accepts image input (discovered metadata, else the
    /// catalog record).
    pub fn model_supports_images(&self, model: &ModelRef) -> Option<bool> {
        if let Some(info) = self.model_info(model) {
            return Some(info.vision);
        }
        self.provider(&model.provider)
            .map(|p| p.model_spec(&model.id).supports_images())
    }

    // ----- resources ---------------------------------------------------------

    /// The loaded prompt resources (skills, templates, themes, SYSTEM.md).
    pub fn resources(&self) -> Arc<ResourceSnapshot> {
        self.inner.resources.read().expect("resources lock").clone()
    }

    /// The resource options in effect (CLI flags).
    pub fn resource_options(&self) -> &ResourceOptions {
        &self.inner.resource_options
    }

    /// Re-read settings, the workspace policy and all prompt resources
    /// (`/reload`). Returns the resource diagnostics.
    pub fn reload_resources(&self) -> Vec<String> {
        self.reload_settings();
        let reload = self
            .inner
            .resources_loaded
            .swap(true, std::sync::atomic::Ordering::SeqCst);
        let reason = if reload { "reload" } else { "startup" };
        let mut options = self.inner.resource_options.clone();
        options.workspace_root = Some(self.workspace_policy().root().to_path_buf());
        let extra = self
            .inner
            .hooks
            .run_resources_discover(&ResourcesDiscoverEvent {
                cwd: self.inner.cwd.clone(),
                reason: reason.into(),
            });
        options.skill_paths.extend(extra.skill_paths);
        options.prompt_template_paths.extend(extra.prompt_paths);
        options.theme_paths.extend(extra.theme_paths);
        let snapshot = load_resources(&self.inner.home, &options);
        let lines = snapshot.diagnostic_lines();
        *self.inner.resources.write().expect("resources lock") = Arc::new(snapshot);
        let files: Vec<PathBuf> = self.context_files().into_iter().map(|f| f.path).collect();
        if !files.is_empty() {
            self.inner
                .hooks
                .emit_instructions_loaded(&InstructionsLoadedEvent {
                    files,
                    reason: if reload { "reload" } else { "session_start" }.into(),
                });
        }
        lines
    }

    /// Run the `input` hooks for text a user (or RPC client, or extension)
    /// is about to submit. Front ends call this before [`Conversation::prompt`].
    pub fn process_input(
        &self,
        text: &str,
        images: Vec<ContentBlock>,
        source: InputSource,
    ) -> Result<InputOutcome> {
        self.inner
            .hooks
            .run_input(text, images, source)
            .map_err(|e| anyhow::anyhow!(e))
    }

    /// Ask `session_before_switch` hooks whether the active session may be
    /// replaced (`reason`: `new` or `resume`); `false` when one cancelled.
    pub fn allow_session_switch(&self, reason: &str, target: Option<&Path>) -> bool {
        !self
            .inner
            .hooks
            .run_session_before_switch(&SessionBeforeSwitchEvent {
                reason: reason.into(),
                target_session_file: target.map(Path::to_path_buf),
            })
    }

    /// Instruction files folded into the system prompt (none with
    /// `--no-context-files`).
    pub fn context_files(&self) -> Vec<ContextFile> {
        if self.inner.no_context_files {
            return Vec::new();
        }
        if let Some(workspace) = self.ssh_workspace() {
            let mut files: Vec<_> =
                crate::prompt::read_context_file(self.inner.home.global_agents_file())
                    .into_iter()
                    .collect();
            files.extend(workspace.context_file());
            files
        } else {
            discover_context_files(&self.inner.home, &self.inner.cwd)
        }
    }

    /// Register extension slash commands (they take precedence over
    /// built-ins, templates and skills).
    pub fn set_extension_commands(&self, commands: Vec<SlashCommand>) {
        *self
            .inner
            .extension_commands
            .write()
            .expect("commands lock") = commands;
    }

    /// The slash command registry: extensions, built-ins, prompt templates,
    /// then `/skill:<name>` commands.
    pub fn slash_commands(&self) -> SlashCommandRegistry {
        let extensions = self
            .inner
            .extension_commands
            .read()
            .expect("commands lock")
            .clone();
        SlashCommandRegistry::build(&extensions, &self.resources())
    }

    /// The prompt history store (`history.jsonl`, `terminal.promptHistoryLimit`).
    pub fn prompt_history(&self) -> PromptHistoryStore {
        PromptHistoryStore::new(&self.inner.home, self.settings().prompt_history_limit())
    }

    // ----- providers and models ---------------------------------------------

    /// The server owns its runtime. Apply its policy to future provider
    /// resolutions, including retries, classifiers and compaction requests.
    pub fn set_cloud_request_filter(&self, filter: Option<provider::RequestFilter>) {
        *self
            .inner
            .cloud_request_filter
            .write()
            .expect("cloud filter") = filter;
    }

    pub fn providers(&self) -> Vec<ProviderConfig> {
        let settings = self.settings();
        let auth = self.inner.auth.read().expect("auth lock");
        let mut providers = provider::configured_providers(&settings, &auth);
        self.inner.backends.merge_into(&mut providers, &settings);
        if let Some(filter) = self
            .inner
            .cloud_request_filter
            .read()
            .expect("cloud filter")
            .as_ref()
        {
            for config in &mut providers {
                config.request_filter = Some(filter.clone());
            }
        }
        providers
    }

    pub fn provider(&self, id: &str) -> Option<ProviderConfig> {
        self.providers().into_iter().find(|p| p.id == id)
    }

    pub fn has_stored_oauth(&self, provider: &str) -> bool {
        matches!(
            self.inner
                .auth
                .read()
                .expect("auth lock")
                .stored_credential(provider),
            Some(crate::auth::Credential::OAuth(_))
        )
    }

    pub fn has_stored_api_key(&self, provider: &str) -> bool {
        self.inner
            .auth
            .read()
            .expect("auth lock")
            .stored_api_key(provider)
            .is_some()
    }

    /// Where `provider`'s credential comes from, as `/status` shows it
    /// (`CLI --api-key`, `auth.json api key`, `auth.json token`, an environment variable,
    /// `key in models.json`, `command in models.json`, `unconfigured`).
    pub fn auth_status_label(&self, provider: &str) -> String {
        let auth = self.inner.auth.read().expect("auth lock");
        if auth.runtime_api_key(provider).is_some() {
            return "CLI --api-key".into();
        }
        match auth.credential(provider) {
            Some(crate::auth::Credential::ApiKey(_)) => return "auth.json api key".into(),
            Some(crate::auth::Credential::OAuth(_)) => return "auth.json token".into(),
            None => {}
        }
        drop(auth);
        if let Some(name) = crate::auth::find_env_vars(provider).first() {
            return (*name).to_string();
        }
        let settings = self.settings();
        let (catalog, _) = provider::model_catalog(&settings);
        let configured = catalog
            .providers
            .iter()
            .find(|p| p.id == provider)
            .and_then(|p| p.api_key.clone())
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        match configured {
            Some(key) if key.starts_with('!') => "command in models.json".into(),
            Some(key) if std::env::var(&key).is_ok_and(|v| !v.is_empty()) => key,
            Some(_) => "key in models.json".into(),
            None => "unconfigured".into(),
        }
    }

    /// Store (or with an empty key, remove) the API key for `provider`.
    pub fn set_api_key(&self, provider: &str, key: &str) -> Result<()> {
        // Do not publish a credential until its save succeeds. Each change
        // starts with a clean dirty set, so it cannot replay an older edit.
        let mut auth = AuthStore::load(self.home())?;
        if key.trim().is_empty() {
            auth.remove_api_key(provider);
        } else {
            auth.set_api_key(provider, key);
        }
        auth.save(&self.inner.home)?;
        self.reload_auth()
    }

    /// Use `key` for `provider` in this process only (`--api-key`); it is
    /// never written to `auth.json`. Reloading persisted credentials preserves it.
    pub fn set_runtime_api_key(&self, provider: &str, key: &str) {
        self.inner
            .auth
            .write()
            .expect("auth lock")
            .set_transient_api_key(provider, key);
        // A CLI override is also supplied on ordinary restarts. Let the
        // credential fingerprint decide whether this is a new account.
        self.inner.catalog_refresh.changed.notify_one();
    }

    fn catalog_login_changed(&self, id: &str) {
        self.inner
            .model_info
            .write()
            .expect("model info lock")
            .retain(|key, _| key.provider != id);
        self.inner.catalog_refresh.invalidate(id);
    }

    /// Re-read `auth.json`, for example after `qt_core::auth::login_and_store`
    /// or `qt_core::auth::logout` changed it.
    pub fn reload_auth(&self) -> Result<()> {
        let revision = AUTH_REVISION.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        let auth = AuthStore::load(self.home())?;
        self.apply_stored_auth(&auth, revision);
        Ok(())
    }

    pub fn auth_revision(&self) -> u64 {
        self.inner
            .auth_revision
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Copy a newer persisted login from a sibling project without disk I/O.
    pub fn sync_stored_auth(&self, source: &Engine) {
        if self.home().root() != source.home().root()
            || source.auth_revision() <= self.auth_revision()
        {
            return;
        }
        let (stored, revision) = {
            let source_auth = source.inner.auth.read().expect("auth lock");
            let mut stored = AuthStore::default();
            stored.replace_stored(&source_auth);
            (stored, source.auth_revision())
        };
        self.apply_stored_auth(&stored, revision);
    }

    fn apply_stored_auth(&self, stored: &AuthStore, revision: u64) {
        let mut current = self.inner.auth.write().expect("auth lock");
        if revision <= self.auth_revision() {
            return;
        }
        let changed: Vec<_> = provider::refresh::PROVIDERS
            .iter()
            .copied()
            .filter(|id| current.stored_credential(id) != stored.stored_credential(id))
            .collect();
        current.replace_stored(stored);
        self.inner
            .auth_revision
            .store(revision, std::sync::atomic::Ordering::Release);
        drop(current);
        for id in changed {
            self.catalog_login_changed(id);
        }
    }

    /// The model from settings, if its provider is usable. A milestone-1
    /// `ollama` provider id is read as `ollama:<first instance>`.
    pub fn default_model(&self) -> Option<ModelRef> {
        let settings = self.settings();
        let provider = settings.default_provider()?;
        let provider =
            crate::migrations::migrate_provider_id(&provider, settings.raw()).unwrap_or(provider);
        let model = ModelRef::new(provider, settings.default_model()?);
        self.provider(&model.provider)
            .filter(ProviderConfig::is_ready)
            .map(|_| model)
    }

    pub fn set_default_model(&self, model: &ModelRef) -> Result<()> {
        self.update_settings(|s| s.set_default_model(&model.provider, &model.id))
    }

    /// Resolve a first-run Codex selection before the background refresh starts.
    pub async fn discover_codex_models(&self) -> Result<Vec<crate::catalog::ModelSpec>> {
        if self.inner.offline || crate::tools::offline_mode_enabled(&self.inner.web) {
            bail!("Model refresh is unavailable in offline mode");
        }
        self.inner
            .catalog_refresh
            .list(self, "openai-codex", false)
            .await
    }

    /// Initial picker contents while asynchronous discovery is running.
    pub fn cached_models(&self) -> Vec<ModelInfo> {
        self.providers()
            .into_iter()
            .filter(|p| p.is_ready() && provider::refresh::managed(p))
            .flat_map(|p| provider::models::model_infos(&p, &p.models))
            .collect()
    }

    /// List ready providers, using cached catalogs until their next deadline.
    pub fn list_models(&self) -> JoinHandle<ModelListing> {
        self.list_models_for_picker(false)
    }

    /// Discover every ready provider. An explicit picker refresh bypasses
    /// the managed providers' ordinary freshness deadlines.
    pub fn list_models_for_picker(&self, force: bool) -> JoinHandle<ModelListing> {
        let providers: Vec<ProviderConfig> = self
            .providers()
            .into_iter()
            .filter(ProviderConfig::is_ready)
            .collect();
        self.list_models_of(providers, force)
    }

    /// List the live models of the ready local providers (Ollama instances)
    /// and remember them, so a bare `--model <ollama id>` resolves.
    pub fn list_local_models(&self) -> JoinHandle<ModelListing> {
        let providers: Vec<ProviderConfig> = self
            .providers()
            .into_iter()
            .filter(|p| p.local && p.is_ready())
            .collect();
        self.list_models_of(providers, false)
    }

    fn list_models_of(
        &self,
        providers: Vec<ProviderConfig>,
        force: bool,
    ) -> JoinHandle<ModelListing> {
        let engine = self.clone();
        let http = self.inner.http.clone();
        let settings = self.settings();
        let offline = self.inner.offline || crate::tools::offline_mode_enabled(&self.inner.web);
        let model_info = self.inner.model_info.clone();
        self.spawn(async move {
            let lookups = providers.into_iter().map(|p| {
                let http = http.clone();
                let settings = settings.clone();
                let engine = engine.clone();
                async move {
                    let result = if provider::refresh::managed(&p) {
                        let specs = if offline {
                            Ok(p.models.as_ref().clone())
                        } else {
                            engine
                                .inner
                                .catalog_refresh
                                .list(&engine, &p.id, force)
                                .await
                        };
                        // A manual refresh reports this request's outcome. Only
                        // ordinary discovery may silently use the saved catalog.
                        if force {
                            specs.map(|models| provider::models::model_infos(&p, &models))
                        } else {
                            provider::models::listing(&p, specs)
                        }
                    } else {
                        provider::list_models(&http, &p, &settings).await
                    }
                    .map_err(|e| format!("{e:#}"));
                    (p.id.clone(), result)
                }
            });
            let listing = futures::future::join_all(lookups).await;
            let mut model_info = model_info.write().expect("model info lock");
            for (provider, result) in &listing {
                if let Ok(models) = result {
                    if provider::refresh::PROVIDERS.contains(&provider.as_str()) {
                        model_info.retain(|key, _| key.provider != *provider);
                    }
                    model_info.extend(
                        models
                            .iter()
                            .map(|model| (model.model_ref(), model.clone())),
                    );
                }
            }
            listing
        })
    }

    /// Refresh the OpenAI, Codex and OpenRouter catalogs (`/model refresh`). Fails
    /// in offline mode with the archived message.
    pub fn refresh_models(&self) -> Result<JoinHandle<ModelListing>> {
        if self.inner.offline || crate::tools::offline_mode_enabled(&self.inner.web) {
            bail!("Model refresh is unavailable in offline mode");
        }
        let providers: Vec<ProviderConfig> = self
            .providers()
            .into_iter()
            .filter(|p| provider::refresh::PROVIDERS.contains(&p.id.as_str()) && p.is_ready())
            .collect();
        Ok(self.list_models_of(providers, true))
    }

    /// Wake at the earliest provider deadline, or when credentials or a
    /// manual refresh change the schedule.
    pub fn start_model_refresh(&self) -> ModelRefresh {
        self.remember_models(&self.cached_models());
        let (tx, rx) = async_channel::unbounded();
        let engine = self.clone();
        let handle = self.spawn(async move {
            let schedule = &engine.inner.catalog_refresh;
            while !engine.inner.offline && !crate::tools::offline_mode_enabled(&engine.inner.web) {
                let mut wait = Duration::from_secs(86400);
                let mut due = Vec::new();
                for p in engine
                    .providers()
                    .into_iter()
                    .filter(|p| p.is_ready() && provider::refresh::managed(p))
                {
                    let delay = schedule.due_in(engine.home(), &p);
                    if delay.is_zero() {
                        due.push(p);
                    } else {
                        wait = wait.min(delay);
                    }
                }
                if !due.is_empty() {
                    let Ok(listing) = engine.list_models_of(due, false).await else {
                        break;
                    };
                    if tx.send(listing).await.is_err() {
                        break;
                    }
                    continue;
                }
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {},
                    _ = schedule.changed.notified() => {},
                }
            }
        });
        ModelRefresh {
            listings: rx,
            handle,
        }
    }

    /// Record model metadata (context windows) from a discovery result.
    pub fn remember_models(&self, models: &[ModelInfo]) {
        let mut map = self.inner.model_info.write().expect("model info lock");
        for m in models {
            map.insert(m.model_ref(), m.clone());
        }
    }

    /// Discovered metadata of `model`.
    pub fn model_info(&self, model: &ModelRef) -> Option<ModelInfo> {
        self.inner
            .model_info
            .read()
            .expect("model info lock")
            .get(model)
            .cloned()
    }

    /// Configured or discovered thinking levels for the selected model.
    pub fn thinking_levels(&self, model: &ModelRef) -> Vec<ThinkingLevel> {
        self.thinking_capabilities(model).0
    }

    fn thinking_capabilities(
        &self,
        model: &ModelRef,
    ) -> (Vec<ThinkingLevel>, Option<ThinkingLevel>) {
        if let Some(provider) = self.provider(&model.provider)
            && let Some(spec) = provider
                .models
                .iter()
                .find(|spec| spec.id.eq_ignore_ascii_case(&model.id))
        {
            return (spec.thinking_levels(), spec.advertised_thinking());
        }
        if let Some(info) = self.model_info(model)
            && !info.thinking_levels.is_empty()
        {
            return (info.thinking_levels, info.advertised_thinking);
        }
        if model.provider == "openrouter" {
            return (vec![ThinkingLevel::Default], None);
        }
        (Vec::new(), None)
    }

    fn effective_thinking(
        &self,
        model: Option<&ModelRef>,
        selected: Option<ThinkingLevel>,
    ) -> ThinkingLevel {
        let (levels, advertised) = model
            .map(|model| self.thinking_capabilities(model))
            .unwrap_or_default();
        selected
            .or_else(|| self.settings().default_thinking_level())
            .or(advertised)
            .unwrap_or_default()
            .clamp_to(&levels)
    }

    /// Every discovered model, sorted by provider and id.
    pub fn known_models(&self) -> Vec<ModelInfo> {
        let mut models: Vec<ModelInfo> = self
            .inner
            .model_info
            .read()
            .expect("model info lock")
            .values()
            .cloned()
            .collect();
        models.sort_by(|a, b| (&a.provider, &a.id).cmp(&(&b.provider, &b.id)));
        models
    }

    /// Known context window of `model`: the discovered value, else the
    /// provider's configured or catalog model spec (so print/JSON runs that
    /// never list models still know it).
    pub fn context_window(&self, model: &ModelRef) -> Option<u64> {
        let discovered = self
            .inner
            .model_info
            .read()
            .expect("model info lock")
            .get(model)
            .and_then(|m| m.context_window)
            .filter(|w| *w > 0);
        discovered.or_else(|| {
            self.provider(&model.provider)?
                .models
                .iter()
                .find(|m| m.id == model.id)
                .map(|m| m.context_window)
                .filter(|w| *w > 0)
        })
    }

    /// `enabledModels` resolved against `available` (Pi
    /// `resolveModelScope`); empty when no patterns are configured.
    pub fn scoped_models(&self, available: &[ModelInfo]) -> ScopeResolution {
        resolve_model_scope(&self.settings().enabled_models(), available)
    }

    /// Persist `enabledModels` (`/scoped-models`).
    pub fn set_enabled_models(&self, patterns: &[String]) -> Result<()> {
        self.update_settings(|s| s.set_enabled_models(patterns))
    }

    // ----- session catalog -------------------------------------------------

    /// Override the session directory (`--session-dir`).
    pub fn set_session_dir(&self, dir: Option<PathBuf>) {
        *self.inner.session_dir_override.write().expect("dir lock") = dir;
    }

    /// The session directory: `--session-dir` > `$PI_CODING_AGENT_SESSION_DIR`
    /// > `sessionDir` setting > `<agent home>/sessions`.
    pub fn session_dir(&self) -> PathBuf {
        let cli = self
            .inner
            .session_dir_override
            .read()
            .expect("dir lock")
            .clone();
        session::resolve_session_dir(
            cli.as_deref(),
            &self.settings(),
            &self.inner.home,
            &self.inner.cwd,
        )
    }

    /// Sessions recorded for the working directory, most recent first.
    pub fn sessions(&self) -> Vec<SessionSummary> {
        session::list_sessions(&self.session_dir(), Some(&self.inner.cwd))
    }

    /// Every session in the session directory, most recent first.
    pub fn all_sessions(&self) -> Vec<SessionSummary> {
        session::list_sessions(&self.session_dir(), None)
    }

    /// Resolve `--session <arg>`: a path, or a session id prefix (sessions
    /// for this working directory win).
    pub fn resolve_session(&self, arg: &str) -> Result<PathBuf> {
        if session::looks_like_path(arg) {
            let path = PathBuf::from(arg);
            return Ok(if path.is_absolute() {
                path
            } else {
                self.inner.cwd.join(path)
            });
        }
        session::resolve_id_prefix(&self.session_dir(), arg, Some(&self.inner.cwd))
    }

    /// Most recently modified session, preferring this working directory.
    pub fn most_recent_session(&self) -> Option<PathBuf> {
        session::most_recent_session(&self.session_dir(), Some(&self.inner.cwd))
    }

    /// Whether `path`'s recorded working directory is gone.
    pub fn session_cwd_issue(&self, path: &Path) -> Option<SessionCwdIssue> {
        session::missing_cwd_issue(path, &self.inner.cwd)
    }

    /// A new conversation; never written to disk with `--no-session`.
    pub fn new_conversation(&self, model: Option<ModelRef>) -> Conversation {
        if self.inner.ephemeral_sessions {
            return self.new_ephemeral_conversation(model);
        }
        let session = Session::create(&self.session_dir(), &self.inner.cwd);
        Conversation::new(self.clone(), session, model, SessionStartReason::New, None)
    }

    /// A new conversation whose header records `parent_session` (Pi
    /// `newSession({parentSession})`), replacing the session file
    /// `previous`. In-memory with `--no-session`.
    pub fn new_conversation_with_parent(
        &self,
        model: Option<ModelRef>,
        parent_session: Option<String>,
        previous: Option<PathBuf>,
    ) -> Conversation {
        let session = if self.inner.ephemeral_sessions {
            Session::in_memory(&self.inner.cwd)
        } else {
            Session::create_with(
                &self.session_dir(),
                &self.inner.cwd,
                session::new_session_id(),
                parent_session.filter(|p| !p.is_empty()),
            )
        };
        Conversation::new(
            self.clone(),
            session,
            model,
            SessionStartReason::New,
            previous,
        )
    }

    /// Resume a session file in place of the session file `previous`
    /// (session switch: `session_start` reason `resume` with
    /// `previousSessionFile`).
    pub fn switch_conversation(
        &self,
        path: &Path,
        previous: Option<PathBuf>,
    ) -> Result<Conversation> {
        self.open_conversation_with(path, None, SessionStartReason::Resume, previous)
    }

    /// A conversation that is never written to disk (`--no-session`).
    pub fn new_ephemeral_conversation(&self, model: Option<ModelRef>) -> Conversation {
        let session = Session::in_memory(&self.inner.cwd);
        Conversation::new(self.clone(), session, model, SessionStartReason::New, None)
    }

    /// Resume a session file. The model comes from the session context when
    /// its provider is usable, else the default model.
    pub fn open_conversation(&self, path: &Path) -> Result<Conversation> {
        self.open_conversation_with(path, None, SessionStartReason::Resume, None)
    }

    /// Resume with the stored working directory replaced (missing-cwd prompt).
    pub fn open_conversation_in(&self, path: &Path, cwd: &Path) -> Result<Conversation> {
        self.open_conversation_with(path, Some(cwd), SessionStartReason::Resume, None)
    }

    fn session_model(&self, model: Option<ModelRef>) -> Option<ModelRef> {
        let settings = self.settings();
        model
            .filter(|m| !m.provider.is_empty() && !m.id.is_empty())
            .map(
                |m| match crate::migrations::migrate_provider_id(&m.provider, settings.raw()) {
                    Some(provider) => ModelRef::new(provider, m.id),
                    None => m,
                },
            )
            .filter(|m| self.provider(&m.provider).is_some_and(|p| p.is_ready()))
            .or_else(|| self.default_model())
    }

    fn open_conversation_with(
        &self,
        path: &Path,
        cwd: Option<&Path>,
        reason: SessionStartReason,
        previous: Option<PathBuf>,
    ) -> Result<Conversation> {
        self.check_session_workspace(path, cwd)?;
        let session = Session::open_with(path, cwd)?;
        let model = self.session_model(session.build_context().model);
        Ok(Conversation::new(
            self.clone(),
            session,
            model,
            reason,
            previous,
        ))
    }

    fn check_session_workspace(&self, path: &Path, cwd_override: Option<&Path>) -> Result<()> {
        let store = crate::projects::ProjectStore::new(self.home());
        if let Some(cwd) = session::recorded_cwd(path)
            && (self.is_ssh_project() || store.is_ssh_state_path(&cwd))
            && (cwd != self.cwd() || cwd_override.is_some_and(|target| target != self.cwd()))
        {
            bail!("Open this thread from its original project");
        }
        Ok(())
    }

    /// `--continue`: the most recent session, or a new one.
    pub fn continue_recent(&self, model: Option<ModelRef>) -> Result<Conversation> {
        match self.most_recent_session() {
            Some(path) => self.open_conversation(&path),
            None => Ok(self.new_conversation(model)),
        }
    }

    /// `--fork <session>`: copy a whole session into a new file
    /// (`fork-<id>`) for this working directory (Pi `forkFrom`).
    pub fn fork_session(&self, source: &Path) -> Result<Conversation> {
        self.check_session_workspace(source, None)?;
        let source_session = Session::open(source).map_err(|e| {
            anyhow::anyhow!(
                "Cannot fork: source session file is empty or invalid: {}: {e:#}",
                source.display()
            )
        })?;
        let id = format!("fork-{}", source_session.id());
        let mut copy = Session::create_with(
            &self.session_dir(),
            &self.inner.cwd,
            id,
            Some(source.to_string_lossy().into_owned()),
        );
        for entry in source_session.entries() {
            copy.append_entry(entry.clone())?;
        }
        if let Some(leaf) = source_session.leaf_id() {
            copy.branch(leaf)?;
        }
        copy.rewrite()?;
        let model = self.session_model(copy.build_context().model);
        Ok(Conversation::new(
            self.clone(),
            copy,
            model,
            SessionStartReason::Fork,
            Some(source.to_path_buf()),
        ))
    }

    /// Import a session JSONL file into the session directory and open it
    /// (Pi `importFromJsonl`). Without `cwd_override`, a missing stored
    /// working directory is an error carrying Pi's message.
    pub fn import_session(&self, path: &Path, cwd_override: Option<&Path>) -> Result<Conversation> {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.inner.cwd.join(path)
        };
        if !resolved.exists() {
            bail!("Session file not found: {}", resolved.display());
        }
        self.check_session_workspace(&resolved, cwd_override)?;
        let dir = self.session_dir();
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let dest = dir.join(
            resolved
                .file_name()
                .context("session path has no file name")?,
        );
        let same = dest.canonicalize().ok() == resolved.canonicalize().ok();
        if !same {
            std::fs::copy(&resolved, &dest)
                .with_context(|| format!("copying {} to {}", resolved.display(), dest.display()))?;
        }
        if cwd_override.is_none()
            && let Some(issue) = self.session_cwd_issue(&dest)
        {
            bail!("{}", issue.error_text());
        }
        self.open_conversation_with(&dest, cwd_override, SessionStartReason::Import, None)
    }

    /// The system prompt for `tools`: resources (SYSTEM.md, APPEND_SYSTEM.md,
    /// `--system-prompt`, skills), context files and the environment block
    /// (workspace root, shell, network, tool permissions).
    pub fn system_prompt(&self, tools: &ToolRegistry) -> String {
        let resources = self.resources();
        let mut files = self.context_files();
        // Desktop project instructions and reference files (projects.json).
        let project = crate::projects::project_context(&self.inner.home, &self.inner.cwd);
        files.extend(project.files.iter().cloned());
        let append = [
            resources.append_system_prompt().map(str::to_string),
            project.instructions_section(),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
        let policy = self.workspace_policy();
        let settings = self.settings();
        let mut runtime = RuntimeMetadata::detect(
            &self.inner.cwd,
            Some(policy.root()),
            settings.shell_path().as_deref(),
            self.inner.offline,
            ToolPolicy {
                queue_mutations: self.inner.mutation_policy == MutationPolicy::Queue,
                allow_external_filesystem_access: policy.allows_external_access(),
            },
            tools.len(),
        );
        let ssh = self.ssh_workspace();
        let cwd = if let Some(workspace) = &ssh {
            let project = &workspace.project;
            runtime.working_directory = Some(format!(
                "{} (SSH: {}@{}:{})",
                project.folder, project.config.user, project.config.host, project.config.port
            ));
            runtime.workspace_root = Some(project.folder.clone());
            runtime.shell = Some("Remote SSH login shell".into());
            runtime.timezone = None;
            runtime.tool_permissions = Some("File tools use the remote workspace. Shell commands run with the remote account's permissions.".into());
            Path::new(&project.folder)
        } else {
            &self.inner.cwd
        };
        let inputs = PromptInputs {
            custom_prompt: resources
                .custom_system_prompt()
                .or_else(|| self.workspace_profile().map(|p| p.system)),
            append_system_prompt: Some(append.as_str()),
            skills: &resources.skills.skills,
            runtime: Some(&runtime),
            ..PromptInputs::new(tools, &files, cwd)
        };
        build_prompt(&inputs)
    }
}

/// A running periodic model refresh; dropping it stops the refresh.
pub struct ModelRefresh {
    /// Listings from each refresh.
    pub listings: Receiver<ModelListing>,
    handle: JoinHandle<()>,
}

impl ModelRefresh {
    pub fn stop(&self) {
        self.handle.abort();
    }

    pub async fn stop_and_wait(mut self) {
        self.stop();
        let _ = (&mut self.handle).await;
    }
}

impl Drop for ModelRefresh {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// How a custom message is delivered (Pi `deliverAs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// After the current turn's tool calls.
    Steer,
    /// When the agent would otherwise stop.
    FollowUp,
    /// Together with the next user prompt.
    NextTurn,
}

/// Options for [`Conversation::navigate_tree`].
#[derive(Debug, Clone, Default)]
pub struct NavigateOptions {
    /// Summarize the branch being left (model-backed).
    pub summarize: bool,
    pub custom_instructions: Option<String>,
    /// Use `custom_instructions` instead of the default summary prompt.
    pub replace_instructions: bool,
    /// Label for the summary entry (or the target when not summarizing).
    pub label: Option<String>,
}

/// Result of a tree navigation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TreeNavigation {
    /// Text of the selected user message, for re-editing.
    pub editor_text: Option<String>,
    pub cancelled: bool,
    pub summary_entry_id: Option<String>,
}

/// A bounded chronological slice of visible messages on one session branch.
#[derive(Default)]
pub struct TranscriptPage {
    pub rows: Vec<(String, AgentMessage)>,
    pub older: bool,
}

/// A forked conversation and the selected user message text.
pub struct Fork {
    pub conversation: Conversation,
    pub selected_text: Option<String>,
}

#[derive(Default)]
struct Pending {
    entries: Vec<EntryKind>,
    params_dirty: bool,
}

pub(crate) struct ConversationState {
    session: Session,
    messages: Vec<AgentMessage>,
    model: Option<ModelRef>,
    thinking: Option<ThinkingLevel>,
    active_tools: Option<Vec<String>>,
    context_window: Option<u64>,
    running: Option<CancellationToken>,
    events: Option<Emitter>,
    usage: Usage,
    queues: MessageQueues,
    pending: Pending,
    retry_attempt: u32,
    overflow_recovery_attempted: bool,
    /// Continuations already appended for turns that spent the whole output
    /// budget on reasoning and produced nothing visible. Reset on user input.
    length_continuation: u32,
    /// User bash results recorded while the agent ran (Pi
    /// `_pendingBashMessages`), flushed when the run ends.
    pending_bash: Vec<BashExecutionMessage>,
    /// Cancels the running user bash command.
    bash_running: Option<CancellationToken>,
}

/// One conversation (session) driven by a front end.
#[derive(Clone)]
pub struct Conversation {
    engine: Engine,
    state: Arc<Mutex<ConversationState>>,
    goal: GoalSlot,
}

impl std::fmt::Debug for Conversation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conversation")
            .field("session_id", &self.session_id())
            .finish_non_exhaustive()
    }
}

fn usage_of(messages: &[AgentMessage]) -> Usage {
    let mut usage = Usage::default();
    for m in messages {
        if let Some(a) = m.as_assistant() {
            usage.add(&a.usage);
        }
    }
    usage
}

fn user_message(text: &str, images: Vec<ContentBlock>) -> AgentMessage {
    let content = if images.is_empty() {
        UserContent::Text(text.to_string())
    } else {
        let mut blocks = vec![ContentBlock::text(text)];
        blocks.extend(images);
        UserContent::Blocks(blocks)
    };
    AgentMessage::Llm(Message::User {
        content,
        timestamp: Some(now_millis()),
    })
}

fn last_assistant(messages: &[AgentMessage]) -> Option<AssistantMessage> {
    messages
        .iter()
        .rev()
        .find_map(|m| m.as_assistant().cloned())
}

fn pop_trailing_assistant(messages: &mut Vec<AgentMessage>, only_errors: bool) {
    if let Some(a) = messages.last().and_then(AgentMessage::as_assistant)
        && (!only_errors || a.stop_reason == StopReason::Error)
    {
        messages.pop();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompactionPoint {
    BeforePrompt,
    BeforeContinuation,
    AfterRun,
}

enum CompactionCheck {
    Nothing,
    /// Overflow recovered; continue the run without a new prompt.
    Retry,
    /// Threshold compaction finished and more work is pending.
    Resume,
}

impl Conversation {
    fn new(
        engine: Engine,
        session: Session,
        model: Option<ModelRef>,
        reason: SessionStartReason,
        previous: Option<PathBuf>,
    ) -> Self {
        let ctx = session.build_context();
        let usage = usage_of(&ctx.messages);
        let names: Vec<&str> = engine.tools().iter().map(|t| t.name()).collect();
        let active_tools = session
            .latest_custom_on_branch(TOOLS_CONFIG_ENTRY_TYPE)
            .flatten()
            .and_then(|d| d.get("enabledTools").cloned())
            .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
            .map(|list| {
                let mut seen = Vec::new();
                for name in list {
                    if (engine.is_ssh_project() || names.contains(&name.as_str()))
                        && !seen.contains(&name)
                    {
                        seen.push(name);
                    }
                }
                seen
            });
        let goal = session
            .latest_custom_on_branch(GOAL_ENTRY_TYPE)
            .flatten()
            .and_then(|d| serde_json::from_value::<Goal>(d).ok());
        let hs = engine.harness_settings();
        let context_window = model.as_ref().and_then(|m| engine.context_window(m));
        let start = SessionEvent::Start {
            reason,
            session_id: session.id().to_string(),
            session_file: session.is_persisted().then(|| session.path().to_path_buf()),
            previous_session_file: previous,
        };
        let conversation = Self {
            state: Arc::new(Mutex::new(ConversationState {
                messages: ctx.messages,
                thinking: ctx.thinking_level.as_deref().and_then(ThinkingLevel::parse),
                session,
                model,
                active_tools,
                context_window,
                running: None,
                events: None,
                usage,
                queues: MessageQueues::new(hs.steering_mode, hs.follow_up_mode),
                pending: Pending::default(),
                retry_attempt: 0,
                overflow_recovery_attempted: false,
                length_continuation: 0,
                pending_bash: Vec::new(),
                bash_running: None,
            })),
            goal: Arc::new(Mutex::new(GoalCell {
                goal,
                dirty: false,
                unsaved_usage: false,
            })),
            engine,
        };
        conversation.scoped_hooks().emit_session(&start);
        conversation
            .engine
            .hooks()
            .emit_conversation_created(&conversation);
        conversation
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, ConversationState> {
        self.state.lock().expect("conversation lock")
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// User, assistant and tool-result messages of the current context.
    pub fn messages(&self) -> Vec<Message> {
        self.lock()
            .messages
            .iter()
            .filter_map(|m| m.as_llm().cloned())
            .collect()
    }
    /// The full agent context including harness messages and summaries.
    pub fn agent_messages(&self) -> Vec<AgentMessage> {
        self.lock().messages.clone()
    }
    pub fn session_path(&self) -> PathBuf {
        self.lock().session.path().to_path_buf()
    }
    pub fn session_id(&self) -> String {
        self.lock().session.id().to_string()
    }
    /// The engine's hooks, run on behalf of this conversation (see
    /// [`Hooks::for_session`]). Must not be called with the state locked.
    fn scoped_hooks(&self) -> Hooks {
        let id = self.lock().session.id().to_string();
        self.engine.hooks().for_session(&id)
    }
    pub fn parent_session(&self) -> Option<String> {
        self.lock().session.parent_session().map(str::to_string)
    }
    pub fn is_persisted(&self) -> bool {
        self.lock().session.is_persisted()
    }
    pub fn model(&self) -> Option<ModelRef> {
        self.lock().model.clone()
    }
    pub fn thinking(&self) -> ThinkingLevel {
        let (model, selected) = {
            let state = self.lock();
            (state.model.clone(), state.thinking)
        };
        self.engine.effective_thinking(model.as_ref(), selected)
    }
    pub fn is_running(&self) -> bool {
        self.lock().running.is_some()
    }
    /// Cumulative usage of all assistant responses.
    pub fn usage(&self) -> Usage {
        self.lock().usage
    }
    /// Context size reported by the latest successful response.
    pub fn context_tokens(&self) -> u64 {
        self.lock()
            .session
            .branch_ancestors(None)
            .take_while(|entry| !matches!(entry.kind, EntryKind::Compaction(_)))
            .filter_map(SessionEntry::message)
            .find_map(|message| match message.as_assistant() {
                Some(a)
                    if !matches!(a.stop_reason, StopReason::Aborted | StopReason::Error)
                        && a.usage.context_tokens() > 0 =>
                {
                    Some(a.usage.context_tokens())
                }
                _ => None,
            })
            .unwrap_or(0)
    }
    /// The current model's context window: set explicitly, else discovered.
    pub fn context_window(&self) -> Option<u64> {
        self.window_of(&self.lock())
    }

    fn window_of(&self, state: &ConversationState) -> Option<u64> {
        state.context_window.or_else(|| {
            state
                .model
                .as_ref()
                .and_then(|m| self.engine.context_window(m))
        })
    }
    /// Set the model's context window (enables threshold auto-compaction).
    pub fn set_context_window(&self, window: Option<u64>) {
        self.lock().context_window = window.filter(|w| *w > 0);
    }

    /// Record an entry now, or at the next save point while running.
    fn record_entry(state: &mut ConversationState, kind: EntryKind) -> Result<()> {
        if state.running.is_some() {
            state.pending.entries.push(kind);
            return Ok(());
        }
        Self::append_kind(&mut state.session, kind)
    }

    fn append_kind(session: &mut Session, kind: EntryKind) -> Result<()> {
        match kind {
            EntryKind::ModelChange { provider, model_id } => {
                session.append_model_change(&provider, &model_id)?;
            }
            EntryKind::ThinkingLevelChange { thinking_level } => {
                session.append_thinking_level_change(&thinking_level)?;
            }
            EntryKind::Custom { custom_type, data } => {
                session.append_custom_entry(&custom_type, data)?;
            }
            EntryKind::SessionInfo { name } => {
                session.append_session_info(name.as_deref().unwrap_or(""))?;
            }
            EntryKind::Label { target_id, label } => {
                session.append_label_change(&target_id, label.as_deref())?;
            }
            other => bail!("cannot record a {other:?} entry directly"),
        }
        Ok(())
    }

    fn flush_pending(state: &mut ConversationState) -> Vec<String> {
        let mut warnings = Vec::new();
        for kind in std::mem::take(&mut state.pending.entries) {
            if let Err(e) = Self::append_kind(&mut state.session, kind) {
                warnings.push(format!("Could not save session: {e:#}"));
            }
        }
        warnings
    }

    /// Switch models. While running, the change applies at the next turn.
    pub fn set_model(&self, model: ModelRef) {
        self.select_model(model, "set");
    }

    /// Switch models, reporting `source` (`set`, `cycle`, `restore`) to
    /// `model_select` hooks.
    pub fn select_model(&self, model: ModelRef, source: &str) {
        let window = self.engine.context_window(&model);
        let previous = {
            let mut state = self.lock();
            if state.model.as_ref() == Some(&model) {
                if window.is_some() {
                    state.context_window = window;
                }
                return;
            }
            state.context_window = window;
            let previous = state.model.replace(model.clone());
            state.pending.params_dirty = true;
            let _ = Self::record_entry(
                &mut state,
                EntryKind::ModelChange {
                    provider: model.provider.clone(),
                    model_id: model.id.clone(),
                },
            );
            previous
        };
        self.scoped_hooks().emit_model_select(&ModelSelectEvent {
            model,
            previous,
            source: source.into(),
        });
    }

    /// Change the thinking level. While running, it applies at the next turn.
    pub fn set_thinking(&self, level: ThinkingLevel) {
        let (model, previous) = {
            let mut state = self.lock();
            if state.thinking == Some(level) {
                return;
            }
            let previous = state.thinking;
            state.thinking = Some(level);
            state.pending.params_dirty = true;
            let _ = Self::record_entry(
                &mut state,
                EntryKind::ThinkingLevelChange {
                    thinking_level: level.as_str().into(),
                },
            );
            (state.model.clone(), previous)
        };
        let previous = self.engine.effective_thinking(model.as_ref(), previous);
        let level = self.engine.effective_thinking(model.as_ref(), Some(level));
        if previous != level {
            self.scoped_hooks()
                .emit_thinking_level_select(&ThinkingLevelSelectEvent {
                    level: level.as_str().into(),
                    previous: previous.as_str().into(),
                });
        }
    }

    /// An approval must still be allowed by the conversation at click time.
    pub fn execute_approved_mutation(&self, id: &str) -> Result<JoinHandle<ToolOutput>> {
        let queue = self.engine.mutation_queue();
        let pending = queue
            .find(id)
            .context("This request is no longer pending")?;
        if queue.session(id).is_some() {
            anyhow::ensure!(
                self.active_tools().contains(&pending.tool_name),
                "The requesting thread no longer permits {}",
                pending.tool_name
            );
        }
        let approval = if queue.session(id).is_some() {
            self.engine.reviews().authorize(self, &pending)?
        } else {
            None
        };
        self.engine
            .approve_for_session(id, Some(&self.session_id()), approval)
    }

    pub fn decision_label(&self, id: &str) -> Option<String> {
        self.engine.inner.reviews.label(id)
    }

    pub fn reject_mutation(&self, id: &str) -> Result<JoinHandle<Result<()>>> {
        let queue = self.engine.mutation_queue();
        // Discard is scoped to this engine and request, even if its thread
        // was deleted. It cannot grant permission or execute a tool.
        anyhow::ensure!(queue.reject(id), "Request is no longer pending");
        let engine = self.engine.clone();
        let id = id.to_owned();
        Ok(self
            .engine
            .spawn(async move { engine.inner.reviews.resolve(&id, false) }))
    }

    pub fn applied_changes(&self) -> Vec<String> {
        self.engine.inner.reviews.applied(&self.session_id())
    }

    /// Older checkpoints remain undoable after a successor run starts,
    /// but only the current run can be continued from a review card.
    pub fn is_current_change(&self, id: &str) -> bool {
        self.engine
            .inner
            .reviews
            .current_applied(&self.session_id(), id)
    }

    pub fn undo_change(&self, id: String) -> Result<JoinHandle<Result<()>>> {
        anyhow::ensure!(
            !self.is_running() && self.applied_changes().contains(&id),
            "Open the idle requesting thread"
        );
        let engine = self.engine.clone();
        Ok(self.engine.spawn(async move {
            engine
                .mutation_queue()
                .undo(&id)
                .await
                .map_err(anyhow::Error::msg)?;
            engine.inner.reviews.resolve(&id, false)
        }))
    }

    /// Continue by sending an explicit follow-up. Never replay the original tool.
    pub async fn continue_after_change(&self, id: &str) -> Result<Receiver<AgentEvent>> {
        let queue = self.engine.mutation_queue();
        let validate = || self.engine.inner.reviews.validate(self, queue, id, None);
        validate()?;
        queue.verify_applied(id).await.map_err(anyhow::Error::msg)?;
        validate()?;
        let text = format!(
            "I approved {id}. The reviewed file change was applied. Continue from the current files without repeating that change."
        );
        if self.engine.inner.desktop_activity {
            self.start_run(vec![user_message(&text, vec![])], None, Some(id.to_owned()))
        } else {
            self.prompt(&text, vec![])
        }
    }

    /// Names of the tools offered to the model.
    pub fn active_tools(&self) -> Vec<String> {
        let state = self.lock();
        match &state.active_tools {
            Some(list) => list.clone(),
            None => self
                .engine
                .tools()
                .iter()
                .map(|t| t.name().to_string())
                .collect(),
        }
    }

    /// Restrict the tool set (persisted as a `tools-config` entry).
    pub fn set_active_tools(&self, names: &[String]) -> Result<()> {
        for name in names {
            if self.engine.tools().get(name).is_none() {
                bail!("Unknown tool: {name}");
            }
        }
        let mut list: Vec<String> = Vec::new();
        for n in names {
            if !list.contains(n) {
                list.push(n.clone());
            }
        }
        let mut state = self.lock();
        state.active_tools = Some(list.clone());
        state.pending.params_dirty = true;
        Self::record_entry(
            &mut state,
            EntryKind::Custom {
                custom_type: TOOLS_CONFIG_ENTRY_TYPE.into(),
                data: Some(json!({ "enabledTools": list })),
            },
        )
    }

    /// Persist extension state as a `custom` entry; while a run is active
    /// it is written at the next save point.
    pub fn append_custom_entry(&self, custom_type: &str, data: Option<Value>) -> Result<()> {
        let mut state = self.lock();
        Self::record_entry(
            &mut state,
            EntryKind::Custom {
                custom_type: custom_type.into(),
                data,
            },
        )
    }

    // ----- session metadata ------------------------------------------------

    pub fn name(&self) -> Option<String> {
        let state = self.lock();
        let pending = state.pending.entries.iter().rev().find_map(|k| match k {
            EntryKind::SessionInfo { name } => Some(name.clone()),
            _ => None,
        });
        match pending {
            Some(name) => name.filter(|n| !n.trim().is_empty()),
            None => state.session.name(),
        }
    }

    /// Set the display name (`/name`); empty clears it.
    pub fn set_name(&self, name: &str) -> Result<()> {
        let session_id = {
            let mut state = self.lock();
            Self::record_entry(
                &mut state,
                EntryKind::SessionInfo {
                    name: Some(name.trim().to_string()),
                },
            )?;
            state.session.id().to_string()
        };
        let name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
        self.scoped_hooks()
            .emit_session(&SessionEvent::NameChanged { session_id, name });
        Ok(())
    }

    /// Set or clear (`None`/empty) a bookmark label on an entry.
    pub fn set_label(&self, entry_id: &str, label: Option<&str>) -> Result<()> {
        let mut state = self.lock();
        if state.session.entry(entry_id).is_none() {
            bail!("Entry {entry_id} not found");
        }
        Self::record_entry(
            &mut state,
            EntryKind::Label {
                target_id: entry_id.into(),
                label: label
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string),
            },
        )
    }

    /// Check thread visibility without cloning transcripts or embedded images.
    pub fn has_user_message(&self) -> bool {
        self.lock()
            .session
            .entries()
            .iter()
            .any(SessionEntry::is_user_message)
    }

    pub fn entries(&self) -> Vec<SessionEntry> {
        self.lock().session.entries().to_vec()
    }
    pub fn entry(&self, id: &str) -> Option<SessionEntry> {
        self.lock().session.entry(id).cloned()
    }
    pub fn leaf_id(&self) -> Option<String> {
        self.lock().session.leaf_id().map(str::to_string)
    }
    /// Find the recorded entry for a completed assistant event.
    pub fn assistant_entry_id(&self, message: &AssistantMessage) -> Option<String> {
        self.lock()
            .session
            .branch_ancestors(None)
            .find(|entry| entry.message().and_then(AgentMessage::as_assistant) == Some(message))
            .map(|entry| entry.id.clone())
    }
    /// Entries on the path root → leaf.
    pub fn branch(&self) -> Vec<SessionEntry> {
        self.lock().session.branch_path(None)
    }
    /// Display history on the active branch, independent of compaction and
    /// provider context. A missing cursor means the branch has changed.
    /// Return at most 64 visible entries and whether older entries remain.
    pub fn transcript_page(&self, before: Option<&str>) -> Option<TranscriptPage> {
        let state = self.lock();
        let mut path = state.session.branch_ancestors(None);
        if let Some(cursor) = before {
            path.find(|entry| entry.id == cursor)?;
        }
        let mut rows = Vec::new();
        let mut older = false;
        for entry in path {
            match &entry.kind {
                EntryKind::Message(AgentMessage::Custom(c)) if !c.display => continue,
                EntryKind::CustomMessage(c) if !c.display => continue,
                EntryKind::Message(_)
                | EntryKind::CustomMessage(_)
                | EntryKind::Compaction(_)
                | EntryKind::BranchSummary(_) => {}
                _ => continue,
            }
            // Leave room for the assistant call when a page starts with
            // parallel tool results. Oversized batches still show orphans.
            if rows.len() >= 64
                || (rows.len() >= 48
                    && !matches!(
                        rows.last(),
                        Some((_, AgentMessage::Llm(Message::ToolResult(_))))
                    ))
            {
                older = true;
                break;
            }
            if let Some(message) = entry
                .compaction_message()
                .or_else(|| entry.context_message())
            {
                rows.push((entry.id.clone(), message));
            }
        }
        rows.reverse();
        Some(TranscriptPage { rows, older })
    }

    pub fn tree(&self) -> SessionTree {
        self.lock().session.tree()
    }
    pub fn label(&self, id: &str) -> Option<String> {
        self.lock().session.label(id).map(str::to_string)
    }

    /// User messages that can start a fork (Pi `getUserMessagesForForking`).
    pub fn user_messages_for_forking(&self) -> Vec<(String, String)> {
        self.lock()
            .session
            .entries()
            .iter()
            .filter_map(|e| match e.message() {
                Some(m) if m.is_user() => m
                    .user_text()
                    .filter(|t| !t.is_empty())
                    .map(|t| (e.id.clone(), t)),
                _ => None,
            })
            .collect()
    }

    pub fn stats(&self) -> SessionStats {
        let state = self.lock();
        let usage = stats::context_usage(
            &state.session.branch_path(None),
            &state.messages,
            self.window_of(&state),
        );
        stats::compute_stats(
            &state.messages,
            state
                .session
                .is_persisted()
                .then(|| state.session.path().to_path_buf()),
            state.session.id().to_string(),
            usage,
        )
    }

    pub fn context_usage(&self) -> Option<ContextUsage> {
        let state = self.lock();
        stats::context_usage(
            &state.session.branch_path(None),
            &state.messages,
            self.window_of(&state),
        )
    }

    // ----- queues ----------------------------------------------------------

    /// Emit a queue update after releasing the lock, so event listeners may
    /// call back into the conversation.
    fn emit_queue(state: std::sync::MutexGuard<'_, ConversationState>) {
        let Some(emit) = state.events.clone() else {
            return;
        };
        let snap = state.queues.snapshot();
        drop(state);
        emit.emit(AgentEvent::QueueUpdate {
            steering: snap.steering,
            follow_up: snap.follow_up,
        });
    }

    /// Queue a steering message, delivered after the current turn's tools
    /// (or at the start of the next run when idle).
    pub fn steer(&self, text: &str, images: Vec<ContentBlock>) -> Result<()> {
        let text = text.trim();
        if text.is_empty() && images.is_empty() {
            bail!("Nothing to send");
        }
        let mut state = self.lock();
        state
            .queues
            .push_steering(text.to_string(), user_message(text, images));
        Self::emit_queue(state);
        Ok(())
    }

    /// Queue a follow-up, delivered when the agent would otherwise stop.
    pub fn follow_up(&self, text: &str, images: Vec<ContentBlock>) -> Result<()> {
        let text = text.trim();
        if text.is_empty() && images.is_empty() {
            bail!("Nothing to send");
        }
        let mut state = self.lock();
        state
            .queues
            .push_follow_up(text.to_string(), user_message(text, images));
        Self::emit_queue(state);
        Ok(())
    }

    /// Deliver the prepared request while retaining only the original composer
    /// input for queue display and restoration. Refuse a turn that just ended.
    pub fn queue_composer_input(
        &self,
        follow_up: bool,
        original: &str,
        attachments: &[ContentBlock],
        prepared: &str,
        images: Vec<ContentBlock>,
    ) -> Result<()> {
        let prepared = prepared.trim();
        anyhow::ensure!(
            !prepared.is_empty() || !images.is_empty(),
            "Nothing to send"
        );
        let message = user_message(prepared, images);
        let mut state = self.lock();
        anyhow::ensure!(
            state.running.is_some(),
            "The run ended. Check the draft and send again."
        );
        state.queues.push_composer(
            follow_up,
            original.to_owned(),
            attachments.to_vec(),
            message,
        );
        Self::emit_queue(state);
        Ok(())
    }

    /// Dequeue and return original text and attachments together.
    pub fn take_composer_queue(&self) -> (QueueSnapshot, Vec<ContentBlock>) {
        let mut state = self.lock();
        let draft = state.queues.take_composer();
        Self::emit_queue(state);
        draft
    }

    pub fn queue(&self) -> QueueSnapshot {
        self.lock().queues.snapshot()
    }

    /// Drop queued steering / follow-up messages, returning their texts.
    pub fn clear_queue(&self) -> QueueSnapshot {
        let mut state = self.lock();
        let cleared = state.queues.clear();
        Self::emit_queue(state);
        cleared
    }

    pub fn set_steering_mode(&self, mode: QueueMode) -> Result<()> {
        self.lock().queues.steering_mode = mode;
        self.engine
            .update_settings(|s| hsettings::set_steering_mode(s, mode))
    }

    pub fn set_follow_up_mode(&self, mode: QueueMode) -> Result<()> {
        self.lock().queues.follow_up_mode = mode;
        self.engine
            .update_settings(|s| hsettings::set_follow_up_mode(s, mode))
    }

    /// Send an extension message (Pi `sendCustomMessage`). While running it
    /// is queued per `delivery`; when idle it is appended to the context,
    /// and with `trigger_turn` a run starts with it.
    pub fn send_custom_message(
        &self,
        message: CustomMessage,
        delivery: Delivery,
        trigger_turn: bool,
    ) -> Result<Option<Receiver<AgentEvent>>> {
        let text = message.content.plain_text();
        {
            let mut state = self.lock();
            if delivery == Delivery::NextTurn {
                state.queues.push_next_turn(message);
                return Ok(None);
            }
            if state.running.is_some() {
                let m = AgentMessage::Custom(message);
                match delivery {
                    Delivery::Steer => state.queues.push_steering(text, m),
                    _ => state.queues.push_follow_up(text, m),
                }
                Self::emit_queue(state);
                return Ok(None);
            }
            if !trigger_turn {
                state.session.append_custom_message_entry(&message)?;
                state.messages.push(AgentMessage::Custom(message));
                return Ok(None);
            }
        }
        self.start_run(vec![AgentMessage::Custom(message)], None, None)
            .map(Some)
    }

    // ----- running ---------------------------------------------------------

    /// Cancel the running agent, retry wait, compaction or summary.
    pub fn abort(&self) {
        if let Some(token) = &self.lock().running {
            token.cancel();
        }
    }

    /// Send a user prompt and start the agent. Events arrive on the receiver,
    /// which closes after `AgentEvent::AgentEnd`.
    pub fn prompt(&self, text: &str, images: Vec<ContentBlock>) -> Result<Receiver<AgentEvent>> {
        let text = text.trim();
        if text.is_empty() && images.is_empty() {
            bail!("Nothing to send");
        }
        let user = user_message(text, images);
        if self.engine.inner.desktop_activity {
            // Do not consume next-turn messages or run prompt hooks until the
            // engine owns a slot and, for persistent sessions, a durable lease.
            return self.start_run(vec![user], None, None);
        }
        let mut messages = vec![user];
        {
            let mut state = self.lock();
            if state.running.is_some() {
                bail!("The agent is already running");
            }
            self.check_ready(&state)?;
            messages.extend(
                state
                    .queues
                    .take_next_turn()
                    .into_iter()
                    .map(AgentMessage::Custom),
            );
        }
        let system = self.prepare_prompt(&mut messages);
        self.start_run(messages, system, None)
    }

    fn prepare_prompt(&self, messages: &mut Vec<AgentMessage>) -> Option<String> {
        let Some(AgentMessage::Llm(prompt)) = messages.first().cloned() else {
            return None;
        };
        let system = self.base_system_prompt();
        let hook_result = self
            .scoped_hooks()
            .run_before_agent_start(&BeforeAgentStartEvent {
                prompt,
                system_prompt: system,
                cwd: self.engine.cwd().to_path_buf(),
            });
        for mut m in hook_result.messages {
            if m.timestamp == 0 {
                m.timestamp = now_millis();
            }
            messages.push(AgentMessage::Custom(m));
        }
        hook_result.system_prompt
    }

    fn check_ready(&self, state: &ConversationState) -> Result<ProviderConfig> {
        let model = state.model.clone().context("No model selected")?;
        let provider = self
            .engine
            .provider(&model.provider)
            .with_context(|| format!("Unknown provider {}", model.provider))?;
        if !provider.is_ready() {
            bail!(crate::auth::missing_credential_message(&provider.id));
        }
        Ok(provider)
    }

    fn tool_registry(&self, state: &ConversationState) -> ToolRegistry {
        let all = self.engine.tools();
        let mut registry = match &state.active_tools {
            None => all,
            Some(names) => all.only(&names.iter().map(String::as_str).collect::<Vec<_>>()),
        };
        let has_goal = self
            .goal
            .lock()
            .expect("goal lock")
            .goal
            .as_ref()
            .is_some_and(|g| g.is_active() || g.status == goals::GoalStatus::BudgetLimited);
        if has_goal {
            registry = registry.with(Arc::new(UpdateGoalTool::new(self.goal.clone())));
        }
        registry
    }

    fn base_system_prompt(&self) -> String {
        let registry = self.tool_registry(&self.lock());
        self.engine.system_prompt(&registry)
    }

    fn build_params(&self, system_override: Option<&str>) -> Result<AgentParams> {
        let state = self.lock();
        let mut provider = self.check_ready(&state)?;
        let model = state.model.clone().context("No model selected")?;
        if crate::ollama::is_compat_provider_id(&provider.id)
            && let Some(info) = self.engine.model_info(&model)
        {
            let mut spec = provider.model_spec(&model.id);
            if spec.image_generation != info.image_generation
                || spec.supports_images() != info.vision
            {
                spec.image_generation = info.image_generation;
                spec.input.retain(|modality| modality != "image");
                if info.vision {
                    spec.input.push("image".into());
                }
                let models = Arc::make_mut(&mut provider.models);
                models.retain(|cached| !cached.id.eq_ignore_ascii_case(&model.id));
                models.push(spec);
            }
        }
        let tools = self.tool_registry(&state);
        let system = match system_override {
            Some(s) => s.to_string(),
            None => self.engine.system_prompt(&tools),
        };
        let tool_env = self
            .engine
            .tool_environment(self.engine.model_supports_images(&model));
        Ok(AgentParams {
            http: self.engine.inner.http.clone(),
            provider,
            thinking: self.engine.effective_thinking(Some(&model), state.thinking),
            model: model.id,
            system,
            tools,
            max_tokens: self.engine.settings().max_output_tokens(),
            cwd: self.engine.cwd().to_path_buf(),
            hooks: self.engine.hooks().for_session(state.session.id()),
            tool_env,
        })
    }

    /// Record model / thinking entries when the context disagrees with the
    /// conversation (first prompt of a new session, resumed sessions).
    fn sync_runtime_entries(state: &mut ConversationState) {
        let ctx_model = state.session.build_context();
        if let Some(model) = state.model.clone()
            && ctx_model.model.as_ref() != Some(&model)
        {
            let _ = state
                .session
                .append_model_change(&model.provider, &model.id);
        }
        if let Some(level) = state.thinking
            && ctx_model
                .thinking_level
                .as_deref()
                .and_then(ThinkingLevel::parse)
                != Some(level)
        {
            let _ = state.session.append_thinking_level_change(level.as_str());
        }
    }

    fn start_run(
        &self,
        messages: Vec<AgentMessage>,
        system_override: Option<String>,
        continuation: Option<String>,
    ) -> Result<Receiver<AgentEvent>> {
        let cancel = CancellationToken::new();
        let (tx, rx) = async_channel::unbounded();
        let emitter = Emitter::for_run(tx, self.scoped_hooks(), self.engine.inner.desktop_activity);
        {
            let mut state = self.lock();
            if state.running.is_some() {
                bail!("The agent is already running");
            }
            self.check_ready(&state)?;
            if !self.engine.inner.desktop_activity {
                if matches!(
                    messages.first(),
                    Some(AgentMessage::Llm(Message::User { .. }))
                ) {
                    state.length_continuation = 0;
                }
                Self::sync_runtime_entries(&mut state);
            }
            if !self.engine.inner.desktop_activity
                && self.engine.mutation_policy() == MutationPolicy::Queue
            {
                self.engine.inner.reviews.begin(
                    state.session.id(),
                    self.engine.ssh_workspace(),
                    None,
                );
            }
            state.running = Some(cancel.clone());
            state.events = Some(emitter.clone());
        }
        let conv = self.clone();
        self.engine.spawn(async move {
            conv.drive(messages, system_override, continuation, cancel, emitter)
                .await;
        });
        Ok(rx)
    }

    fn finish_run(&self, emitter: &Emitter, started: bool) {
        let (mut warnings, bash) = {
            let mut state = self.lock();
            state.running = None;
            state.events = None;
            state.pending.params_dirty = false;
            let warnings = Self::flush_pending(&mut state);
            if started {
                self.engine
                    .inner
                    .reviews
                    .finish(state.session.id(), state.session.leaf_id());
            }
            let bash = std::mem::take(&mut state.pending_bash);
            (warnings, bash)
        };
        for message in bash {
            let message = AgentMessage::BashExecution(message);
            if let Err(e) = self.append_context_message(&message) {
                warnings.push(format!("Could not save session: {e:#}"));
            }
            emitter.message(&message);
        }
        {
            let mut cell = self.goal.lock().expect("goal lock");
            if std::mem::take(&mut cell.unsaved_usage) {
                cell.dirty = true;
            }
        }
        self.persist_goal_if_dirty();
        for w in warnings {
            emitter.emit(AgentEvent::Warning(w));
        }
    }

    fn append_context_message(&self, message: &AgentMessage) -> Result<()> {
        let mut state = self.lock();
        state.messages.push(message.clone());
        state.session.append_message(message).map(|_| ())
    }

    async fn drive(
        self,
        prompts: Vec<AgentMessage>,
        system_override: Option<String>,
        continuation: Option<String>,
        cancel: CancellationToken,
        emitter: Emitter,
    ) {
        let Ok(activity) = self.admit(&cancel, &emitter, continuation.as_deref()).await else {
            return;
        };
        let mut prompts = prompts;
        let system_override = if activity.is_some()
            && matches!(
                prompts.first(),
                Some(AgentMessage::Llm(Message::User { .. }))
            ) {
            let conv = self.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                let system = conv.prepare_prompt(&mut prompts);
                (prompts, system)
            })
            .await;
            let Ok((messages, system)) = prepared else {
                emitter.receipt(AgentEvent::Warning("Prompt preparation stopped".into()));
                if let Some(activity) = activity {
                    activity.finish(RunOutcome::Failed, &emitter).await;
                }
                self.finish_run(&emitter, false);
                return;
            };
            prompts = messages;
            system
        } else {
            system_override
        };
        let activity = if let Some(mut activity) = activity {
            // A prompt hook can wait on I/O. Recheck immediately before the
            // old review is superseded and its successor consumes the queue.
            if let Some(change) = continuation.as_deref()
                && let Err(error) = self.check_reserved_change(change).await
            {
                emitter.receipt(AgentEvent::Warning(format!("Cannot continue · {error:#}")));
                activity.finish(RunOutcome::Failed, &emitter).await;
                self.finish_run(&emitter, false);
                return;
            }
            if cancel.is_cancelled() {
                activity.finish(RunOutcome::Cancelled, &emitter).await;
                self.finish_run(&emitter, false);
                return;
            }
            activity.activate(&self, &emitter);
            let mut state = self.lock();
            Self::sync_runtime_entries(&mut state);
            if matches!(
                prompts.first(),
                Some(AgentMessage::Llm(Message::User { .. }))
            ) {
                state.length_continuation = 0;
                prompts.splice(
                    1..1,
                    state
                        .queues
                        .take_next_turn()
                        .into_iter()
                        .map(AgentMessage::Custom),
                );
            }
            Some(activity)
        } else {
            None
        };
        emitter.emit(AgentEvent::AgentStart);
        if !self.engine.inner.no_context_files
            && let Some(workspace) = self.engine.ssh_workspace()
        {
            tokio::select! {
                _ = workspace.refresh_context_file() => {},
                _ = cancel.cancelled() => {},
            }
        }
        // Probe once before constructing the first request so the worker's
        // cached hello schemas, including host-side index tools, are exposed
        // to the model. Failure is intentionally non-fatal: existing direct
        // SSH/SFTP tools retain their previous behaviour.
        if let Some(workspace) = self.engine.ssh_workspace() {
            tokio::select! {
                result = workspace.prepare_worker() => {
                    if let Err(error) = result {
                        tracing::debug!("Remote qt worker unavailable: {error:#}");
                    }
                },
                _ = cancel.cancelled() => {},
            }
        }
        let mut total = Usage::default();
        let selected = self.lock().model.clone();
        if let Some(model) = selected
            && crate::ollama::is_compat_provider_id(&model.provider)
            && !self.engine.inner.offline
            && self.engine.model_info(&model).is_none()
            && let Some(provider) = self.engine.provider(&model.provider)
            && (!provider.models.iter().any(|spec| spec.id == model.id)
                || (!provider.model_spec(&model.id).supports_images()
                    && prompts.iter().any(|prompt| {
                        matches!(prompt, AgentMessage::Llm(Message::User {
                            content: UserContent::Blocks(blocks), ..
                        }) if blocks.iter().any(|block| matches!(block, ContentBlock::Image { .. })))
                    })))
        {
            let mut discovery = self.engine.list_models_of(vec![provider], false);
            tokio::select! {
                _ = &mut discovery => {}
                _ = cancel.cancelled() => discovery.abort(),
            }
        }
        // Pi checks compaction before sending a prompt (catches aborted responses).
        let previous = last_assistant(&self.lock().messages);
        if let Some(prev) = previous {
            self.check_compaction(&prev, CompactionPoint::BeforePrompt, &cancel, &emitter)
                .await;
        }
        let mut run_outcome = RunOutcome::Failed;
        let mut pending = prompts;
        let mut continuation_run = pending.iter().any(
            |m| matches!(m, AgentMessage::Custom(c) if c.custom_type == GOAL_CONTINUATION_TYPE),
        );
        loop {
            if cancel.is_cancelled() {
                break;
            }
            run_outcome = RunOutcome::Failed;
            let params = match self.build_params(system_override.as_deref()) {
                Ok(p) => p,
                Err(e) => {
                    emitter.emit(AgentEvent::Warning(format!("{e:#}")));
                    break;
                }
            };
            let outcome = self
                .run_once(
                    params,
                    std::mem::take(&mut pending),
                    system_override.as_deref(),
                    &cancel,
                    &emitter,
                )
                .await;
            total.add(&outcome.usage);
            if cancel.is_cancelled() {
                break;
            }
            let Some(last) = outcome.last_assistant.clone() else {
                break;
            };
            run_outcome = match last.stop_reason {
                StopReason::Error => RunOutcome::Failed,
                StopReason::Aborted => RunOutcome::Cancelled,
                _ => RunOutcome::Completed,
            };
            if self.handle_retry(&last, &cancel, &emitter).await {
                continue;
            }
            if cancel.is_cancelled() {
                break;
            }
            match self
                .check_compaction(&last, CompactionPoint::AfterRun, &cancel, &emitter)
                .await
            {
                CompactionCheck::Retry | CompactionCheck::Resume => continue,
                CompactionCheck::Nothing => {}
            }
            if let Some(next) = self.goal_continuation(&last, &outcome, continuation_run) {
                pending = vec![next];
                continuation_run = true;
                continue;
            }
            if self.length_continuation(&last, &emitter) {
                pending = vec![AgentMessage::Custom(CustomMessage::new(
                    LENGTH_CONTINUATION_TYPE,
                    UserContent::Text(LENGTH_CONTINUATION_PROMPT.into()),
                    false,
                ))];
                continuation_run = false;
                continue;
            }
            break;
        }
        let aborted = cancel.is_cancelled();
        if aborted {
            run_outcome = RunOutcome::Cancelled;
        }
        self.finish_activity(activity, run_outcome, &emitter).await;
        emitter.emit(AgentEvent::AgentEnd {
            usage: total,
            aborted,
        });
    }

    async fn run_once(
        &self,
        params: AgentParams,
        prompts: Vec<AgentMessage>,
        system_override: Option<&str>,
        cancel: &CancellationToken,
        emitter: &Emitter,
    ) -> LoopOutcome {
        let context = self.lock().messages.clone();
        let state = self.state.clone();
        let goal = self.goal.clone();
        let record_emitter = emitter.clone();
        let engine = self.engine.clone();
        let session = self.session_id();
        let model = self.model();
        // Wall time is charged to the goal per assistant message, so time
        // spent before the model completes the goal is kept.
        let mut goal_clock = Instant::now();
        let mut record = move |message: &AgentMessage| -> Result<(), String> {
            let mut retry_success = None;
            let mut budget_crossed = None;
            let result = {
                let mut s = state.lock().expect("conversation lock");
                s.messages.push(message.clone());
                match message {
                    AgentMessage::Llm(Message::User { .. }) => {
                        s.overflow_recovery_attempted = false;
                    }
                    AgentMessage::Llm(Message::Assistant(a)) => {
                        s.usage.add(&a.usage);
                        if a.stop_reason != StopReason::Error {
                            s.overflow_recovery_attempted = false;
                            if s.retry_attempt > 0 {
                                retry_success = Some(s.retry_attempt);
                                s.retry_attempt = 0;
                            }
                        }
                        let u = &a.usage;
                        let tokens = u.input_tokens
                            + u.output_tokens
                            + u.cache_read_tokens
                            + u.cache_write_tokens;
                        let seconds = goal_clock.elapsed().as_secs();
                        goal_clock += Duration::from_secs(seconds);
                        let mut cell = goal.lock().expect("goal lock");
                        if let Some(g) = cell.goal.as_mut() {
                            let before = (g.tokens_used, g.time_used_seconds);
                            let crossed = g.account(seconds as i64, tokens as i64);
                            let changed = before != (g.tokens_used, g.time_used_seconds);
                            if crossed {
                                budget_crossed = Some(goals::budget_limit_prompt(g));
                                cell.dirty = true;
                            }
                            if changed {
                                cell.unsaved_usage = true;
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(prompt) = &budget_crossed {
                    let m = CustomMessage::new(
                        GOAL_CONTINUATION_TYPE,
                        UserContent::Text(prompt.clone()),
                        false,
                    );
                    s.queues
                        .push_steering("Goal budget reached".into(), AgentMessage::Custom(m));
                }
                let r = match message {
                    AgentMessage::Custom(c) => s.session.append_custom_message_entry(c),
                    other => s.session.append_message(other),
                };
                r.map(|_| ()).map_err(|e| format!("{e:#}"))
            };
            if let AgentMessage::Llm(Message::ToolResult(r)) = message
                && let Some(details) = &r.details
                && details["status"] == "pending_approval"
                && let Some(id) = details["mutation_id"].as_str()
                && let Err(e) = engine.inner.reviews.track(
                    (!engine.inner.ephemeral_sessions)
                        .then(|| crate::activity::ActivityStore::decisions(engine.home())),
                    engine.cwd(),
                    engine.mutation_queue(),
                    &session,
                    model.clone(),
                    id,
                )
            {
                engine.mutation_queue().reject(id);
                record_emitter.emit(AgentEvent::Warning(format!(
                    "Unable to retain decision {id}. Request cancelled: {e:#}"
                )));
            }
            if let Some(attempt) = retry_success {
                record_emitter.emit(AgentEvent::RetryEnd {
                    success: true,
                    attempt,
                    final_error: None,
                });
            }
            result
        };
        let steer_state = self.state.clone();
        let mut steering = move || -> Vec<AgentMessage> {
            let mut s = steer_state.lock().expect("conversation lock");
            let taken = s.queues.take_steering();
            if !taken.is_empty() {
                Self::emit_queue(s);
            }
            taken
        };
        let follow_state = self.state.clone();
        let mut follow_up = move || -> Vec<AgentMessage> {
            let mut s = follow_state.lock().expect("conversation lock");
            let taken = s.queues.take_follow_up();
            if !taken.is_empty() {
                Self::emit_queue(s);
            }
            taken
        };
        let me = self.clone();
        let boundary_emitter = emitter.clone();
        let system_override = system_override.map(str::to_string);
        let mut turn_end = move || -> Option<AgentParams> {
            // Queue a changed goal first so this save point writes it.
            me.persist_goal_if_dirty();
            let (warnings, dirty) = {
                let mut s = me.state.lock().expect("conversation lock");
                let w = Self::flush_pending(&mut s);
                let dirty = std::mem::take(&mut s.pending.params_dirty);
                (w, dirty)
            };
            for w in warnings {
                boundary_emitter.emit(AgentEvent::Warning(w));
            }
            if !dirty {
                return None;
            }
            match me.build_params(system_override.as_deref()) {
                Ok(p) => Some(p),
                Err(e) => {
                    boundary_emitter.emit(AgentEvent::Warning(format!("{e:#}")));
                    None
                }
            }
        };
        let before_continuation =
            |last: &AssistantMessage| -> BoxFuture<'_, Option<Vec<AgentMessage>>> {
                let last = last.clone();
                Box::pin(async move {
                    let result = self
                        .check_compaction(
                            &last,
                            CompactionPoint::BeforeContinuation,
                            cancel,
                            emitter,
                        )
                        .await;
                    matches!(result, CompactionCheck::Resume).then(|| self.lock().messages.clone())
                })
            };
        let mut callbacks = LoopCallbacks {
            record: &mut record,
            steering: &mut steering,
            follow_up: &mut follow_up,
            turn_end: &mut turn_end,
            before_continuation: Some(&before_continuation),
        };
        run_loop(params, context, prompts, cancel, emitter, &mut callbacks).await
    }

    /// Pi `_handleRetryableError`. Returns true when the run should continue.
    async fn handle_retry(
        &self,
        last: &AssistantMessage,
        cancel: &CancellationToken,
        emitter: &Emitter,
    ) -> bool {
        let settings = self.engine.harness_settings().retry;
        let window = self.window_of(&self.lock());
        if !settings.enabled || !is_retryable_error(last, window) {
            return false;
        }
        let attempt = {
            let mut s = self.lock();
            s.retry_attempt += 1;
            s.retry_attempt
        };
        if attempt > settings.max_retries {
            self.lock().retry_attempt = 0;
            emitter.emit(AgentEvent::RetryEnd {
                success: false,
                attempt: attempt - 1,
                final_error: last.error_message.clone(),
            });
            return false;
        }
        let delay_ms = settings.delay_ms(attempt);
        emitter.emit(AgentEvent::RetryStart {
            attempt,
            max_attempts: settings.max_retries,
            delay_ms,
            error: last
                .error_message
                .clone()
                .unwrap_or_else(|| "Unknown error".into()),
        });
        pop_trailing_assistant(&mut self.lock().messages, false);
        let slept = tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(delay_ms)) => true,
            _ = cancel.cancelled() => false,
        };
        if !slept {
            self.lock().retry_attempt = 0;
            emitter.emit(AgentEvent::RetryEnd {
                success: false,
                attempt,
                final_error: Some("Retry cancelled".into()),
            });
            return false;
        }
        true
    }

    /// Pi `_checkCompaction`: overflow recovery and threshold compaction.
    async fn check_compaction(
        &self,
        last: &AssistantMessage,
        point: CompactionPoint,
        cancel: &CancellationToken,
        emitter: &Emitter,
    ) -> CompactionCheck {
        let settings = self.engine.harness_settings().compaction;
        if !settings.enabled
            || (point != CompactionPoint::BeforePrompt && last.stop_reason == StopReason::Aborted)
        {
            return CompactionCheck::Nothing;
        }
        let (window, same_model, compaction_ts) = {
            let s = self.lock();
            let same = s
                .model
                .as_ref()
                .is_some_and(|m| m.provider == last.provider && m.id == last.model);
            let ts = s.messages.first().and_then(|message| match message {
                AgentMessage::CompactionSummary(summary) => Some(summary.timestamp),
                _ => None,
            });
            (self.window_of(&s), same, ts)
        };
        if point != CompactionPoint::BeforeContinuation
            && let Some(ts) = compaction_ts
            && last.timestamp.unwrap_or(0) <= ts
        {
            return CompactionCheck::Nothing;
        }
        if point != CompactionPoint::BeforeContinuation
            && same_model
            && is_context_overflow(last, window)
        {
            let attempted = std::mem::replace(&mut self.lock().overflow_recovery_attempted, true);
            if attempted {
                emitter.emit(AgentEvent::CompactionEnd {
                    reason: CompactionReason::Overflow,
                    result: None,
                    aborted: false,
                    will_retry: false,
                    error: Some(OVERFLOW_RECOVERY_FAILED.into()),
                });
                return CompactionCheck::Nothing;
            }
            pop_trailing_assistant(&mut self.lock().messages, false);
            let will_retry = point == CompactionPoint::AfterRun;
            let result = self
                .run_compaction(
                    CompactionReason::Overflow,
                    None,
                    will_retry,
                    cancel,
                    emitter,
                )
                .await;
            if result.is_ok() {
                pop_trailing_assistant(&mut self.lock().messages, true);
                if will_retry {
                    return CompactionCheck::Retry;
                }
            }
            return CompactionCheck::Nothing;
        }
        let Some(window) = window else {
            return CompactionCheck::Nothing;
        };
        let tokens = if point == CompactionPoint::BeforeContinuation {
            // Tool results and queued messages appended since the last response
            // are part of the next request, but absent from its reported usage.
            estimate_context_tokens(&self.lock().messages).tokens
        } else if last.stop_reason == StopReason::Error {
            let state = self.lock();
            let estimate = estimate_context_tokens(&state.messages);
            let Some(index) = estimate.last_usage_index else {
                return CompactionCheck::Nothing;
            };
            if let (Some(ts), Some(a)) = (compaction_ts, state.messages[index].as_assistant())
                && a.timestamp.unwrap_or(0) <= ts
            {
                return CompactionCheck::Nothing;
            }
            estimate.tokens
        } else {
            calculate_context_tokens(&last.usage)
        };
        if should_compact(tokens, window, &settings) {
            let result = self
                .run_compaction(CompactionReason::Threshold, None, false, cancel, emitter)
                .await;
            if result.is_ok()
                && (point == CompactionPoint::BeforeContinuation
                    || (point == CompactionPoint::AfterRun && self.lock().queues.has_queued()))
            {
                return CompactionCheck::Resume;
            }
        }
        CompactionCheck::Nothing
    }

    fn summarizer(&self) -> Result<Summarizer> {
        let state = self.lock();
        let provider = self.check_ready(&state)?;
        let model = state.model.clone().context("No model selected")?;
        Ok(Summarizer {
            system: self.engine.workspace_profile().map(|p| p.summary),
            http: self.engine.inner.http.clone(),
            provider,
            model: model.id,
            max_output_tokens: self.engine.settings().max_output_tokens(),
            context_window: self.window_of(&state),
        })
    }

    /// Run one tool-less completion with no conversation or workspace context.
    ///
    /// This deliberately uses the summarizer request path instead of the agent
    /// parameters, which keeps the supplied prompt as the request's only user
    /// message.
    pub fn isolated_completion(
        &self,
        system: &'static str,
        prompt: String,
    ) -> anyhow::Result<JoinHandle<anyhow::Result<String>>> {
        self.isolated_completion_for(None, system, prompt)
    }

    /// Pin an explicitly previewed request to the provider and model displayed
    /// at confirmation. Check the owned request configuration before dispatch.
    pub fn isolated_completion_for(
        &self,
        expected: Option<&ModelRef>,
        system: &'static str,
        prompt: String,
    ) -> anyhow::Result<JoinHandle<anyhow::Result<String>>> {
        let mut summarizer = self.summarizer()?;
        if let Some(model) = expected {
            anyhow::ensure!(
                model.provider == summarizer.provider.id && model.id == summarizer.model,
                "Model changed. Review the destination again."
            );
        }
        summarizer.system = Some(system);
        // Ollama can spend the entire isolated reply budget on reasoning
        // when the Off effort is omitted. Only adjust this request's copy.
        if crate::ollama::is_ollama_provider_id(&summarizer.provider.id) {
            let mut spec = summarizer.provider.model_spec(&summarizer.model);
            if spec.reasoning && spec.mapped_level(ThinkingLevel::Off).is_none() {
                spec.thinking_level_map
                    .insert("off".into(), Some("none".into()));
                summarizer.provider.models = Arc::new(vec![spec]);
            }
        }
        let max_tokens = summarizer.max_output_tokens as u64;
        Ok(self.engine.runtime_handle().spawn(async move {
            summarizer
                .complete(prompt, max_tokens, &CancellationToken::new())
                .await
                .map_err(|error| anyhow::Error::msg(error.to_string()))
        }))
    }

    /// Run one compaction with start/end events. Pi `compact` /
    /// `_runAutoCompaction`.
    async fn run_compaction(
        &self,
        reason: CompactionReason,
        custom_instructions: Option<String>,
        will_retry: bool,
        cancel: &CancellationToken,
        emitter: &Emitter,
    ) -> Result<CompactionResult, String> {
        emitter.emit(AgentEvent::CompactionStart { reason });
        let end = |result: Option<CompactionResult>,
                   aborted: bool,
                   error: Option<String>,
                   retry: bool| {
            emitter.emit(AgentEvent::CompactionEnd {
                reason,
                result,
                aborted,
                will_retry: retry,
                error,
            });
        };
        let fail_text = |m: &str| match reason {
            CompactionReason::Manual => format!("Compaction failed: {m}"),
            CompactionReason::Overflow => format!("Context overflow recovery failed: {m}"),
            CompactionReason::Threshold => format!("Auto-compaction failed: {m}"),
        };
        let summarizer = match self.summarizer() {
            Ok(s) => s,
            Err(e) => {
                let msg = format!("{e:#}");
                let error = (reason == CompactionReason::Manual).then(|| fail_text(&msg));
                end(None, false, error, false);
                return Err(msg);
            }
        };
        let settings = self.engine.harness_settings().compaction;
        let path = self.lock().session.branch_path(None);
        let Some(prep) = prepare_compaction(&path, &settings) else {
            let msg = if path
                .last()
                .is_some_and(|e| matches!(e.kind, EntryKind::Compaction(_)))
            {
                "Already compacted"
            } else {
                "Nothing to compact (session too small)"
            };
            let error = (reason == CompactionReason::Manual).then(|| fail_text(msg));
            end(None, false, error, false);
            return Err(msg.into());
        };
        if reason == CompactionReason::Threshold
            && prep.messages_to_summarize.is_empty()
            && prep.turn_prefix_messages.is_empty()
        {
            end(None, false, None, false);
            return Err("Nothing to compact (session too small)".into());
        }
        let hooks = self.scoped_hooks();
        let mut from_hook = false;
        let mut provided = None;
        if hooks.has_before_compact() {
            let decision = hooks.run_before_compact(&BeforeCompactEvent {
                reason,
                preparation: prep.clone(),
                branch_entries: path.clone(),
                custom_instructions: custom_instructions.clone(),
            });
            if decision.cancel {
                let error =
                    (reason == CompactionReason::Manual).then(|| fail_text("Compaction cancelled"));
                end(None, true, error, false);
                return Err("Compaction cancelled".into());
            }
            if let Some(c) = decision.compaction {
                provided = Some(c);
                from_hook = true;
            }
        }
        let result = match provided {
            Some(c) => c,
            None => match compaction::compact(
                &prep,
                &summarizer,
                custom_instructions.as_deref(),
                cancel,
            )
            .await
            {
                Ok(r) => r,
                Err(SummaryError::Aborted) => {
                    end(None, true, None, false);
                    return Err("Compaction cancelled".into());
                }
                Err(SummaryError::Failed(m)) => {
                    end(None, false, Some(fail_text(&m)), false);
                    return Err(m);
                }
            },
        };
        if cancel.is_cancelled() {
            end(None, true, None, false);
            return Err("Compaction cancelled".into());
        }
        let appended = {
            let mut s = self.lock();
            let r = s.session.append_compaction(CompactionEntry {
                summary: result.summary.clone(),
                first_kept_entry_id: result.first_kept_entry_id.clone(),
                tokens_before: result.tokens_before,
                details: result.details.clone(),
                from_hook: from_hook.then_some(true),
            });
            s.messages = s.session.build_context().messages;
            let id = s.session.leaf_id().unwrap_or_default().to_string();
            (r, id, s.session.id().to_string())
        };
        if let Err(e) = appended.0 {
            emitter.emit(AgentEvent::Warning(format!(
                "Could not save session: {e:#}"
            )));
        }
        hooks.emit_session(&SessionEvent::Compact {
            session_id: appended.2,
            entry_id: appended.1,
            result: result.clone(),
            from_hook,
        });
        end(Some(result.clone()), false, None, will_retry);
        Ok(result)
    }

    /// Manually compact the context (`/compact [instructions]`). Events
    /// (`CompactionStart` / `CompactionEnd`) arrive on the receiver, which
    /// closes when the compaction is done.
    pub fn compact(&self, custom_instructions: Option<&str>) -> Result<Receiver<AgentEvent>> {
        let cancel = CancellationToken::new();
        let (tx, rx) = async_channel::unbounded();
        let emitter = Emitter::for_run(tx, self.scoped_hooks(), self.engine.inner.desktop_activity);
        {
            let mut state = self.lock();
            if state.running.is_some() {
                bail!("The agent is already running");
            }
            self.check_ready(&state)?;
            if !self.engine.inner.desktop_activity
                && self.engine.mutation_policy() == MutationPolicy::Queue
            {
                self.engine.inner.reviews.begin(
                    state.session.id(),
                    self.engine.ssh_workspace(),
                    None,
                );
            }
            state.running = Some(cancel.clone());
            state.events = Some(emitter.clone());
        }
        let conv = self.clone();
        let instructions = custom_instructions
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.engine.spawn(async move {
            let Ok(mut activity) = conv.admit(&cancel, &emitter, None).await else {
                return;
            };
            if let Some(activity) = &mut activity {
                activity.activate(&conv, &emitter);
            }
            let result = conv
                .run_compaction(
                    CompactionReason::Manual,
                    instructions,
                    false,
                    &cancel,
                    &emitter,
                )
                .await;
            let outcome = if cancel.is_cancelled() {
                RunOutcome::Cancelled
            } else if result.is_err() {
                RunOutcome::Failed
            } else {
                RunOutcome::Completed
            };
            conv.finish_activity(activity, outcome, &emitter).await;
        });
        Ok(rx)
    }

    // ----- tree, fork, clone ----------------------------------------------

    /// Move to another entry of the session tree (Pi `navigateTree`).
    /// Selecting a user message moves to its parent and returns its text for
    /// editing; optionally the abandoned branch is summarized first.
    pub fn navigate_tree(
        &self,
        target_id: &str,
        options: NavigateOptions,
    ) -> JoinHandle<Result<TreeNavigation>> {
        let conv = self.clone();
        let target_id = target_id.to_string();
        self.engine
            .spawn(async move { conv.navigate_tree_inner(target_id, options).await })
    }

    async fn navigate_tree_inner(
        &self,
        target_id: String,
        options: NavigateOptions,
    ) -> Result<TreeNavigation> {
        let cancel = CancellationToken::new();
        let (old_leaf, target, entries) = {
            let mut state = self.lock();
            if state.running.is_some() {
                bail!("The agent is already running");
            }
            let old_leaf = state.session.leaf_id().map(str::to_string);
            if old_leaf.as_deref() == Some(target_id.as_str()) {
                return Ok(TreeNavigation::default());
            }
            let target = state
                .session
                .entry(&target_id)
                .cloned()
                .with_context(|| format!("Entry {target_id} not found"))?;
            if options.summarize && state.model.is_none() {
                bail!("No model available for summarization");
            }
            let (entries, _) = compaction::collect_entries_for_branch_summary(
                &state.session,
                old_leaf.as_deref(),
                &target_id,
            );
            state.running = Some(cancel.clone());
            (old_leaf, target, entries)
        };
        let mut options = options;
        let decision = self
            .scoped_hooks()
            .run_session_before_tree(&SessionBeforeTreeEvent {
                target_id: target_id.clone(),
                old_leaf_id: old_leaf.clone(),
                user_wants_summary: options.summarize,
                custom_instructions: options.custom_instructions.clone(),
                replace_instructions: options.replace_instructions,
                label: options.label.clone(),
                entries_to_summarize: entries.clone(),
            });
        if decision.cancel {
            self.lock().running = None;
            return Ok(TreeNavigation {
                cancelled: true,
                ..Default::default()
            });
        }
        if decision.custom_instructions.is_some() {
            options.custom_instructions = decision.custom_instructions;
        }
        if let Some(replace) = decision.replace_instructions {
            options.replace_instructions = replace;
        }
        if decision.label.is_some() {
            options.label = decision.label;
        }
        let hook_summary = decision.summary.and_then(|v| {
            let summary = v.get("summary")?.as_str()?.to_string();
            Some((summary, v.get("details").cloned()))
        });
        let result = self
            .navigate_tree_finish(old_leaf, target, entries, options, hook_summary, &cancel)
            .await;
        {
            let mut state = self.lock();
            state.running = None;
            // Entries recorded while the summary ran (names, labels) land now.
            let _ = Self::flush_pending(&mut state);
        }
        result
    }

    async fn navigate_tree_finish(
        &self,
        old_leaf: Option<String>,
        target: SessionEntry,
        entries: Vec<SessionEntry>,
        options: NavigateOptions,
        hook_summary: Option<(String, Option<Value>)>,
        cancel: &CancellationToken,
    ) -> Result<TreeNavigation> {
        let mut summary: Option<(String, Option<Value>)> = None;
        if let Some(provided) = hook_summary.filter(|_| options.summarize) {
            summary = Some(provided);
        } else if options.summarize && !entries.is_empty() {
            let summarizer = self.summarizer()?;
            let reserve = self.engine.harness_settings().branch_summary_reserve_tokens;
            match compaction::generate_branch_summary(
                &entries,
                &summarizer,
                options.custom_instructions.as_deref(),
                options.replace_instructions,
                reserve,
                cancel,
            )
            .await
            {
                Ok(s) => summary = Some((s.summary.clone(), Some(s.details()))),
                Err(SummaryError::Aborted) => {
                    return Ok(TreeNavigation {
                        cancelled: true,
                        ..Default::default()
                    });
                }
                Err(SummaryError::Failed(m)) => bail!("{m}"),
            }
        }
        let (new_leaf, editor_text) = match &target.kind {
            EntryKind::Message(m) if m.is_user() => (target.parent_id.clone(), m.user_text()),
            EntryKind::CustomMessage(c) => (target.parent_id.clone(), Some(c.content.plain_text())),
            _ => (Some(target.id.clone()), None),
        };
        let mut state = self.lock();
        let mut summary_entry_id = None;
        if let Some((text, details)) = summary {
            let id =
                state
                    .session
                    .branch_with_summary(new_leaf.as_deref(), &text, details, None)?;
            if let Some(label) = options.label.as_deref().filter(|l| !l.trim().is_empty()) {
                state.session.append_label_change(&id, Some(label))?;
            }
            summary_entry_id = Some(id);
        } else {
            match new_leaf.as_deref() {
                None => state.session.reset_leaf(),
                Some(id) => state.session.branch(id)?,
            }
            if let Some(label) = options.label.as_deref().filter(|l| !l.trim().is_empty()) {
                state.session.append_label_change(&target.id, Some(label))?;
            }
        }
        let ctx = state.session.build_context();
        if state.thinking.is_none() {
            state.thinking = ctx.thinking_level.as_deref().and_then(ThinkingLevel::parse);
        }
        state.messages = ctx.messages;
        state.usage = usage_of(&state.messages);
        let event = SessionEvent::Tree {
            session_id: state.session.id().to_string(),
            old_leaf_id: old_leaf,
            new_leaf_id: state.session.leaf_id().map(str::to_string),
            summary_entry_id: summary_entry_id.clone(),
        };
        drop(state);
        self.scoped_hooks().emit_session(&event);
        Ok(TreeNavigation {
            editor_text,
            cancelled: false,
            summary_entry_id,
        })
    }

    /// Fork into a new session file. With `at == false` (Pi default
    /// "before"), `entry_id` must be a user message: the new session ends at
    /// its parent and its text is returned for editing. With `at == true`
    /// the new session ends at `entry_id`.
    pub fn fork(&self, entry_id: &str, at: bool) -> Result<Fork> {
        let decision = self
            .scoped_hooks()
            .run_session_before_fork(&SessionBeforeForkEvent {
                entry_id: entry_id.into(),
                position: if at { "at" } else { "before" }.into(),
            });
        if decision.cancel {
            bail!("Fork cancelled by an extension");
        }
        let state = self.lock();
        if state.running.is_some() {
            bail!("The agent is already running");
        }
        let entry = state
            .session
            .entry(entry_id)
            .cloned()
            .context("Invalid entry ID for forking")?;
        let (target, selected_text) = if at {
            (Some(entry.id.clone()), None)
        } else {
            match entry.message() {
                Some(m) if m.is_user() => (entry.parent_id.clone(), m.user_text()),
                _ => bail!("Invalid entry ID for forking"),
            }
        };
        let id = format!("fork-{}", state.session.id());
        let previous = state
            .session
            .is_persisted()
            .then(|| state.session.path().to_path_buf());
        let session = match target {
            Some(leaf) => {
                let mut s = state.session.clone();
                s.create_branched_session(&leaf, id)?;
                s
            }
            None if state.session.is_persisted() => Session::create_with(
                state.session.dir(),
                state.session.cwd(),
                id,
                previous.as_ref().map(|p| p.to_string_lossy().into_owned()),
            ),
            None => Session::in_memory(state.session.cwd()),
        };
        let model = state.model.clone();
        let thinking = state.thinking;
        drop(state);
        let conversation = Conversation::new(
            self.engine.clone(),
            session,
            model,
            SessionStartReason::Fork,
            previous,
        );
        if let Some(thinking) = thinking {
            conversation.lock().thinking = Some(thinking);
        }
        Ok(Fork {
            conversation,
            selected_text: selected_text.filter(|_| !decision.skip_conversation_restore),
        })
    }

    /// Copy the whole session (every branch) into a new file `clone-<id>`.
    pub fn clone_session(&self) -> Result<Conversation> {
        let state = self.lock();
        let id = format!("clone-{}", state.session.id());
        let session = state.session.clone_to(id)?;
        let model = state.model.clone();
        let previous = state
            .session
            .is_persisted()
            .then(|| state.session.path().to_path_buf());
        drop(state);
        Ok(Conversation::new(
            self.engine.clone(),
            session,
            model,
            SessionStartReason::Clone,
            previous,
        ))
    }

    /// Notify listeners that this conversation is being closed and stop it.
    pub fn shutdown(&self) {
        self.shutdown_with("quit", None);
    }

    /// [`Self::shutdown`] with Pi's reason (`quit`, `reload`, `new`,
    /// `resume`, `fork`) and the session being switched to.
    pub fn shutdown_with(&self, reason: &str, target_session_file: Option<&Path>) {
        self.abort();
        let (session_id, session_file) = {
            let s = self.lock();
            (
                s.session.id().to_string(),
                s.session
                    .is_persisted()
                    .then(|| s.session.path().to_path_buf()),
            )
        };
        self.scoped_hooks().emit_session(&SessionEvent::Shutdown {
            session_id,
            session_file,
            reason: reason.into(),
            target_session_file: target_session_file.map(Path::to_path_buf),
        });
    }

    // ----- goals -----------------------------------------------------------

    pub fn goal(&self) -> Option<Goal> {
        self.goal.lock().expect("goal lock").goal.clone()
    }

    fn persist_goal(&self, goal: Option<&Goal>) -> Result<()> {
        let data = goal
            .map(|g| serde_json::to_value(g).unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        let mut state = self.lock();
        state.pending.params_dirty = true;
        Self::record_entry(
            &mut state,
            EntryKind::Custom {
                custom_type: GOAL_ENTRY_TYPE.into(),
                data: Some(data).filter(|d| !d.is_null()),
            },
        )
    }

    fn persist_goal_if_dirty(&self) {
        let goal = {
            let mut cell = self.goal.lock().expect("goal lock");
            if !std::mem::take(&mut cell.dirty) {
                return;
            }
            cell.unsaved_usage = false;
            cell.goal.clone()
        };
        let _ = self.persist_goal(goal.as_ref());
    }

    /// Set a new active goal and start working on it when idle.
    pub fn set_goal(
        &self,
        objective: &str,
        token_budget: Option<i64>,
    ) -> Result<Option<Receiver<AgentEvent>>> {
        let objective = objective.trim();
        if objective.is_empty() {
            bail!("{}", goals::GOAL_USAGE);
        }
        let goal = Goal::new(objective, token_budget);
        {
            let mut cell = self.goal.lock().expect("goal lock");
            cell.goal = Some(goal.clone());
            cell.dirty = false;
            cell.unsaved_usage = false;
        }
        self.persist_goal(Some(&goal))?;
        if self.is_running() || !goal.is_active() {
            return Ok(None);
        }
        self.start_goal_continuation(&goal).map(Some)
    }

    /// Run `/goal <args>`; the receiver is set when a continuation started.
    pub fn goal_command(
        &self,
        args: &str,
    ) -> Result<(GoalCommandOutput, Option<Receiver<AgentEvent>>)> {
        let running = self.is_running();
        let (output, goal) = {
            let mut cell = self.goal.lock().expect("goal lock");
            let out = goals::goal_command(&mut cell.goal, args, running);
            cell.dirty = false;
            (out, cell.goal.clone())
        };
        if output.changed {
            self.persist_goal(goal.as_ref())?;
        }
        if let Some(steer) = &output.steer {
            let m = CustomMessage::new(
                GOAL_CONTINUATION_TYPE,
                UserContent::Text(steer.clone()),
                false,
            );
            let mut state = self.lock();
            state
                .queues
                .push_steering("Goal objective updated".into(), AgentMessage::Custom(m));
            Self::emit_queue(state);
        }
        let rx = match (&output.continuation, goal) {
            (Some(_), Some(g)) if !running => Some(self.start_goal_continuation(&g)?),
            _ => None,
        };
        Ok((output, rx))
    }

    fn start_goal_continuation(&self, goal: &Goal) -> Result<Receiver<AgentEvent>> {
        let m = CustomMessage::new(
            GOAL_CONTINUATION_TYPE,
            UserContent::Text(goals::continuation_prompt(goal)),
            false,
        );
        self.start_run(vec![AgentMessage::Custom(m)], None, None)
    }

    /// The next continuation message when an active goal should keep going.
    /// A continuation turn that made no tool calls ends the chain so a model
    /// with nothing left to do cannot spin.
    fn goal_continuation(
        &self,
        last: &AssistantMessage,
        outcome: &LoopOutcome,
        continuation_run: bool,
    ) -> Option<AgentMessage> {
        if last.stop_reason != StopReason::Stop || self.lock().queues.has_queued() {
            return None;
        }
        if continuation_run && outcome.tool_calls == 0 {
            return None;
        }
        let goal = self.goal.lock().expect("goal lock").goal.clone()?;
        if !goal.is_active() {
            return None;
        }
        Some(AgentMessage::Custom(CustomMessage::new(
            GOAL_CONTINUATION_TYPE,
            UserContent::Text(goals::continuation_prompt(&goal)),
            false,
        )))
    }

    /// A turn ended on the output limit with no visible text and no tool
    /// call: the model spent the whole budget reasoning. Continue it (up to
    /// [`MAX_LENGTH_CONTINUATIONS`] times) so it can produce an answer. Once
    /// the budget is spent, warn instead of leaving the turn looking empty.
    fn length_continuation(&self, last: &AssistantMessage, emitter: &Emitter) -> bool {
        if last.stop_reason != StopReason::Length
            || !last.tool_calls().next().is_none()
            || !last.text().trim().is_empty()
        {
            return false;
        }
        let mut state = self.lock();
        if state.queues.has_queued() {
            return false;
        }
        if state.length_continuation >= MAX_LENGTH_CONTINUATIONS {
            drop(state);
            emitter.emit(AgentEvent::Warning(REASONING_LIMIT_WARNING.into()));
            return false;
        }
        state.length_continuation += 1;
        true
    }
}

/// An extension known to the runtime, for `/status` and `/context`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtensionInfo {
    pub name: String,
    pub path: PathBuf,
    pub manifest: Value,
}

/// Lines for the `/context memory` section, supplied by the memory runtime.
pub type MemoryContextFn = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

impl Engine {
    /// Describe the loaded extensions (`/status`, `/context resources`).
    pub fn set_extensions_info(&self, extensions: Vec<ExtensionInfo>) {
        *self.inner.extensions.write().expect("extensions lock") = extensions;
    }

    pub fn extensions_info(&self) -> Vec<ExtensionInfo> {
        self.inner
            .extensions
            .read()
            .expect("extensions lock")
            .clone()
    }

    /// Install the memory runtime's `/context memory` lines.
    pub fn set_memory_context(&self, provider: Option<MemoryContextFn>) {
        *self.inner.memory_context.write().expect("memory lock") = provider;
    }

    pub fn memory_context_lines(&self) -> Option<Vec<String>> {
        let provider = self
            .inner
            .memory_context
            .read()
            .expect("memory lock")
            .clone();
        provider.map(|f| f())
    }

    /// The most recent provider request of any conversation (JSON view),
    /// for `/context messages`.
    pub fn last_provider_request(&self) -> Option<Value> {
        self.inner
            .last_request
            .read()
            .expect("request lock")
            .clone()
    }
}

/// JSON view of a provider request.
fn request_json(request: &provider::Request) -> Value {
    json!({
        "model": request.model,
        "system": request.system,
        "messages": request.messages,
        "tools": request
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.parameters}))
            .collect::<Vec<_>>(),
        "maxTokens": request.max_tokens,
        "thinking": request.thinking.as_str(),
    })
}

/// A running user `!command`.
pub struct UserBash {
    /// Output tail while the command runs.
    pub output: Receiver<String>,
    /// The recorded `bashExecution` message.
    pub result: JoinHandle<BashExecutionMessage>,
}

impl Conversation {
    /// Every tool the engine offers (active or not).
    pub fn tool_set(&self) -> ToolRegistry {
        self.engine.tools()
    }

    /// Enable or disable one tool (`/tools` toggle).
    pub fn set_tool_enabled(&self, name: &str, enabled: bool) -> Result<()> {
        let mut active = self.active_tools();
        active.retain(|n| n != name);
        if enabled {
            if self.engine.tools().get(name).is_none() {
                bail!("Unknown tool: {name}");
            }
            active.push(name.to_string());
        }
        self.set_active_tools(&active)
    }

    /// The system prompt the next run would send.
    pub fn system_prompt(&self) -> String {
        self.base_system_prompt()
    }

    /// Messages resolved from the session file (Pi `buildSessionContext`).
    pub fn session_context_messages(&self) -> Vec<AgentMessage> {
        self.lock().session.build_context().messages
    }

    /// Model and thinking level recorded on the current branch.
    pub fn session_context_settings(&self) -> (Option<ModelRef>, String) {
        let ctx = self.lock().session.build_context();
        (
            ctx.model,
            ctx.thinking_level.unwrap_or_else(|| "automatic".into()),
        )
    }

    /// Queued steering, follow-up and next-turn messages.
    pub fn queued_messages(&self) -> Vec<AgentMessage> {
        self.lock().queues.messages()
    }

    /// Problems found while loading the session file.
    pub fn session_diagnostics(&self) -> Vec<String> {
        self.lock().session.diagnostics().to_vec()
    }

    pub fn session_header(&self) -> session::SessionHeader {
        self.lock().session.header().clone()
    }

    /// Text of the latest assistant answer (`/copy`).
    pub fn last_assistant_text(&self) -> Option<String> {
        crate::export::last_assistant_text(&self.lock().messages)
    }

    /// Prompts submitted in this session, newest first, for Up/Down history:
    /// the header's `promptHistory` (every submitted line, including
    /// `/commands` and `!shell` lines; archived qt), or for sessions without
    /// one (Pi files, older qt sessions) the user messages with consecutive
    /// duplicates collapsed.
    pub fn prompt_history(&self) -> Vec<String> {
        session_prompt_history(&self.lock().session)
    }

    /// Record a submitted composer line in the session header's
    /// `promptHistory` (`terminal.promptHistoryLimit` entries), rewriting
    /// the session file once it has been written.
    pub fn record_prompt(&self, prompt: &str) -> Result<()> {
        let limit = self.engine.settings().prompt_history_limit();
        let mut state = self.lock();
        let current = session_prompt_history(&state.session);
        let next = crate::history::push_session_prompt(&current, prompt, limit);
        state.session.set_prompt_history(&next)
    }

    /// The whole session (every branch) as HTML.
    pub fn export_html_string(&self) -> String {
        let state = self.lock();
        let path = state.session.path().display().to_string();
        crate::export::render_session_html(state.session.header(), state.session.entries(), &path)
    }
}

fn session_prompt_history(session: &Session) -> Vec<String> {
    if let Some(history) = session.prompt_history() {
        return history;
    }
    let mut out: Vec<String> = Vec::new();
    for entry in session.entries().iter().rev() {
        if let Some(text) = entry
            .message()
            .filter(|m| m.is_user())
            .and_then(AgentMessage::user_text)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            && out.last() != Some(&text)
        {
            out.push(text);
        }
    }
    out
}

impl Conversation {
    /// Export to HTML at `path`, or `qt-session-<id>.html` in the working
    /// directory. Returns the written path.
    pub fn export_html(&self, path: Option<&Path>) -> Result<PathBuf> {
        let target = match path {
            Some(p) => p.to_path_buf(),
            None => self
                .engine
                .cwd()
                .join(crate::export::default_html_filename(&self.session_path())),
        };
        crate::export::write_export(&target, &self.export_html_string())?;
        Ok(target)
    }

    /// Export the session as JSONL (header and all entries).
    pub fn export_jsonl(&self, path: &Path) -> Result<()> {
        let text = {
            let state = self.lock();
            crate::export::render_session_jsonl(state.session.header(), state.session.entries())
        };
        crate::export::write_export(path, &text)
    }

    /// Whether a user `!command` is running.
    pub fn is_bash_running(&self) -> bool {
        self.lock().bash_running.is_some()
    }

    /// Cancel the running user `!command`.
    pub fn abort_bash(&self) {
        if let Some(token) = &self.lock().bash_running {
            token.cancel();
        }
    }

    /// Run a user `!command` (`!!command` with `exclude_from_context`). The
    /// result is recorded as a `bashExecution` message: immediately when
    /// idle, else when the running turn ends (Pi `recordBashResult`).
    pub fn run_bash(&self, command: &str, exclude_from_context: bool) -> Result<UserBash> {
        let command = command.trim().to_string();
        if command.is_empty() {
            bail!("Nothing to run");
        }
        let cancel = CancellationToken::new();
        {
            let mut state = self.lock();
            if state.bash_running.is_some() {
                bail!("A bash command is already running. Press Esc to cancel it first.");
            }
            state.bash_running = Some(cancel.clone());
        }
        self.scoped_hooks().emit_user_bash(&UserBashEvent {
            command: command.clone(),
            exclude_from_context,
            cwd: self.engine.cwd().to_path_buf(),
        });
        let (tx, rx) = async_channel::unbounded();
        let mut env = self.engine.tool_environment(None);
        env.policy =
            Arc::new(WorkspacePolicy::confined(self.engine.cwd()).with_external_access(true));
        let ctx = env
            .context(self.engine.cwd().to_path_buf())
            .with_cancel(cancel)
            .with_progress(Arc::new(move |text: String| {
                let _ = tx.try_send(text);
            }));
        let conv = self.clone();
        let result = self.engine.spawn(async move {
            let mut message = crate::tools::execute_user_command(&command, &ctx).await;
            message.exclude_from_context = exclude_from_context;
            conv.record_bash_result(message.clone());
            message
        });
        Ok(UserBash { output: rx, result })
    }

    /// Append a message to the context and session (tests only).
    #[cfg(test)]
    pub(crate) fn push_message_for_test(&self, message: AgentMessage) {
        self.append_context_message(&message).expect("append");
    }

    /// Record a bash result run outside [`Self::run_bash`] (extensions).
    pub fn record_bash_result(&self, message: BashExecutionMessage) {
        let emitter = {
            let mut state = self.lock();
            state.bash_running = None;
            if state.running.is_some() {
                state.pending_bash.push(message);
                return;
            }
            state.events.clone()
        };
        let message = AgentMessage::BashExecution(message);
        let _ = self.append_context_message(&message);
        if let Some(emitter) = emitter {
            emitter.message(&message);
        }
    }

    /// Process `@file` arguments and send the combined message (archived
    /// `prepare_initial_message`). Error diagnostics abort the prompt.
    pub fn prompt_with_files(
        &self,
        text: &str,
        file_args: &[String],
        stdin: Option<&str>,
    ) -> Result<(Receiver<AgentEvent>, Vec<crate::input::FileDiagnostic>)> {
        let auto_resize = self.engine.settings().image_auto_resize();
        let files = crate::input::process_file_arguments(file_args, self.engine.cwd(), auto_resize);
        if let Some(error) = files
            .diagnostics
            .iter()
            .find(|d| d.severity == crate::input::DiagnosticSeverity::Error)
        {
            bail!("{}", error.message);
        }
        let message = crate::input::build_initial_message(stdin, &files.text, Some(text));
        let rx = self.prompt(&message, files.images)?;
        Ok((rx, files.diagnostics))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_auth_tracks_logout_without_transferring_runtime_keys() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let a = Engine::new(home.clone(), dir.path()).unwrap();
        let b = Engine::new(home.clone(), dir.path()).unwrap();
        let foreign = Engine::new(AgentHome::new(dir.path().join("other")), dir.path()).unwrap();
        a.set_runtime_api_key("openrouter", "private-a");
        b.set_runtime_api_key("openai", "private-b");
        a.set_api_key("openrouter", "stored").unwrap();
        b.sync_stored_auth(&a);
        foreign.sync_stored_auth(&a);
        assert_eq!(
            a.provider("openrouter").unwrap().api_key.as_deref(),
            Some("private-a")
        );
        assert_eq!(
            b.provider("openrouter").unwrap().api_key.as_deref(),
            Some("stored")
        );
        assert_eq!(
            b.provider("openai").unwrap().api_key.as_deref(),
            Some("private-b")
        );
        assert!(!foreign.has_stored_api_key("openrouter"));
        crate::auth::logout(&home, "openrouter").unwrap();
        b.reload_auth().unwrap();
        a.sync_stored_auth(&b);
        assert!(!a.has_stored_api_key("openrouter"));
        a.set_api_key("groq", "later").unwrap();
        let raw = std::fs::read_to_string(home.auth_path()).unwrap();
        assert!(!raw.contains("private-") && !raw.contains("stored"));
        std::fs::write(home.auth_path(), "{broken").unwrap();
        assert!(a.set_api_key("groq", "bad").is_err());
        assert_eq!(
            std::fs::read_to_string(home.auth_path()).unwrap(),
            "{broken"
        );
        assert_eq!(
            a.inner
                .auth
                .read()
                .unwrap()
                .stored_api_key("groq")
                .as_deref(),
            Some("later")
        );
    }

    #[test]
    fn project_settings_writes_preserve_sibling_changes_and_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let a = Engine::new(home.clone(), dir.path()).unwrap();
        let b = Engine::new(home.clone(), dir.path()).unwrap();
        a.update_settings(|s| s.set_default_model("provider", "model"))
            .unwrap();
        b.update_settings(|s| {
            s.raw_mut().insert("quietStartup".into(), json!(true));
        })
        .unwrap();
        let saved = Settings::load(&home).unwrap();
        assert_eq!(saved.default_model().as_deref(), Some("model"));
        assert_eq!(saved.raw()["quietStartup"], true);
        let before = std::fs::read(home.settings_path()).unwrap();
        let rejected = a.try_update_settings(|latest| {
            assert_eq!(latest.raw()["quietStartup"], true);
            latest.set_default_model("stale", "rejected");
            bail!("stale draft")
        });
        assert!(rejected.is_err());
        assert_eq!(std::fs::read(home.settings_path()).unwrap(), before);
        std::fs::write(home.settings_path(), "{partial").unwrap();
        assert!(
            a.update_settings(|s| s.set_default_model("p", "other"))
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(home.settings_path()).unwrap(),
            "{partial"
        );
        assert_eq!(
            a.global_settings().default_model().as_deref(),
            Some("model")
        );
    }

    #[test]
    fn isolated_completion_sends_only_its_explicit_system_and_prompt() {
        use crate::harness::test_server;

        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let (port, requests) = engine.block_on(test_server::serve(vec![test_server::text(
            "isolated response",
        )]));
        engine
            .update_settings(|settings| {
                settings.raw_mut().insert(
                    "ollama".into(),
                    json!({"instances": [{
                        "id": "mock",
                        "models": [{"name":"mock","capabilities":["thinking"]}],
                        "baseUrl": format!("http://127.0.0.1:{port}"),
                    }]}),
                );
            })
            .unwrap();
        let conversation = engine.new_conversation(Some(ModelRef::new("ollama:mock", "mock")));
        conversation.push_message_for_test(AgentMessage::Llm(Message::user_text(
            "conversation history must not be sent",
        )));

        let unexpected = ModelRef::new("other-provider", "mock");
        assert!(
            conversation
                .isolated_completion_for(Some(&unexpected), "isolated system", "private".into())
                .is_err()
        );
        let unexpected = ModelRef::new("ollama:mock", "other-model");
        assert!(
            conversation
                .isolated_completion_for(Some(&unexpected), "isolated system", "private".into())
                .is_err()
        );
        let handle = conversation
            .isolated_completion_for(
                conversation.model().as_ref(),
                "isolated system",
                "explicit prompt".into(),
            )
            .unwrap();
        assert_eq!(
            engine.block_on(async { handle.await.unwrap().unwrap() }),
            "isolated response"
        );

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(
            request["messages"],
            json!([
                {"role": "system", "content": "isolated system"},
                {"role": "user", "content": [{"type": "text", "text": "explicit prompt"}]},
            ])
        );
        assert!(request.get("tools").is_none());
        assert_eq!(request["reasoning_effort"], "none");
        assert!(
            !request
                .to_string()
                .contains("conversation history must not be sent")
        );
    }

    #[test]
    fn discovered_compat_vision_reaches_the_request_model_spec() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        engine
            .update_settings(|settings| {
                settings.raw_mut().insert(
                    "ollama".into(),
                    json!({"instances": [{
                        "id": "plex",
                        "kind": "openai-compatible",
                        "baseUrl": "http://plex.invalid",
                        "models": [{"name": "qwen4"}]
                    }]}),
                );
            })
            .unwrap();
        let model = ModelRef::new("openai-compatible:plex", "qwen4");
        engine.remember_models(&[ModelInfo {
            provider: model.provider.clone(),
            id: model.id.clone(),
            vision: true,
            ..Default::default()
        }]);

        let conversation = engine.new_conversation(Some(model));
        let params = conversation.build_params(None).unwrap();
        assert!(params.provider.model_spec(&params.model).supports_images());
    }

    #[test]
    fn project_instructions_and_files_reach_the_system_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let cwd = dir.path().join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("spec.md"), "Spec says: use tabs.").unwrap();
        let engine = Engine::new(home.clone(), &cwd).unwrap();
        let before = engine.system_prompt(&engine.tools());
        assert!(!before.contains("# Project Instructions"));
        crate::projects::ProjectStore::new(&home)
            .configure(
                &cwd,
                "",
                "Answer in French.",
                vec!["spec.md".into()],
                Vec::new(),
            )
            .unwrap();
        // Read at each request: no reload needed.
        let prompt = engine.system_prompt(&engine.tools());
        assert!(prompt.contains("# Project Instructions\n\nAnswer in French."));
        let spec = cwd.canonicalize().unwrap().join("spec.md");
        assert!(prompt.contains(&format!("## {}\n\nSpec says: use tabs.", spec.display())));
    }

    #[test]
    fn hooks_run_with_the_session_of_their_conversation() {
        use crate::harness::hooks::hook_session;
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        engine
            .hooks()
            .add_session_listener(Arc::new(move |e: &SessionEvent| {
                if let SessionEvent::NameChanged { session_id, .. } = e {
                    log.lock()
                        .unwrap()
                        .push((session_id.clone(), hook_session()));
                }
            }));
        let a = engine.new_conversation(None);
        let b = engine.new_conversation(None);
        a.set_name("first").unwrap();
        b.set_name("second").unwrap();
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            [
                (a.session_id(), Some(a.session_id())),
                (b.session_id(), Some(b.session_id())),
            ]
        );
        // Outside a hook there is no session.
        assert_eq!(hook_session(), None);
    }

    #[test]
    fn transcript_pages_follow_active_ancestry_across_compaction() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let c = engine.new_conversation(None);
        let push =
            |text: &str| c.push_message_for_test(AgentMessage::Llm(Message::user_text(text)));
        push("root");
        let root = c.leaf_id().unwrap();
        push("abandoned");
        let sibling = c.leaf_id().unwrap();
        {
            let mut state = c.lock();
            state.session.branch(&root).unwrap();
            state
                .session
                .append_custom_message_entry(&CustomMessage {
                    custom_type: "internal".into(),
                    display: false,
                    content: UserContent::Text("hidden".into()),
                    details: None,
                    timestamp: 0,
                })
                .unwrap();
            state
                .session
                .append_compaction(CompactionEntry {
                    summary: "Chart missing".into(),
                    first_kept_entry_id: root.clone(),
                    tokens_before: 500,
                    details: None,
                    from_hook: None,
                })
                .unwrap();
        }
        for i in 0..48 {
            push(&i.to_string());
        }
        let page = c.transcript_page(None).unwrap();
        assert!(page.older);
        assert_eq!(page.rows.len(), 48);
        let earlier = c.transcript_page(Some(&page.rows[0].0)).unwrap();
        assert!(!earlier.older);
        assert_eq!(earlier.rows.len(), 2);
        assert_eq!(earlier.rows[0].0, root);
        assert!(
            matches!(&earlier.rows[1].1,AgentMessage::CompactionSummary(m) if m.summary == "Chart missing")
        );
        assert!(c.transcript_page(Some(&sibling)).is_none());
    }

    #[test]
    fn new_conversation_with_parent_and_switch_report_lineage() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let starts = Arc::new(Mutex::new(Vec::new()));
        let log = starts.clone();
        engine
            .hooks()
            .add_session_listener(Arc::new(move |e: &SessionEvent| {
                if let SessionEvent::Start {
                    reason,
                    previous_session_file,
                    ..
                } = e
                {
                    log.lock()
                        .unwrap()
                        .push((*reason, previous_session_file.clone()));
                }
            }));
        let first = engine.new_conversation(None);
        first.push_message_for_test(AgentMessage::Llm(Message::user_text("hi")));
        first.push_message_for_test(AgentMessage::Llm(Message::Assistant(AssistantMessage {
            stop_reason: StopReason::Stop,
            ..Default::default()
        })));
        let parent = first.session_path();
        let child = engine.new_conversation_with_parent(
            None,
            Some(parent.to_string_lossy().into_owned()),
            Some(parent.clone()),
        );
        assert_eq!(
            child.parent_session().as_deref(),
            Some(parent.to_string_lossy().as_ref())
        );
        assert_ne!(child.session_id(), first.session_id());
        let switched = engine
            .switch_conversation(&parent, Some(child.session_path()))
            .unwrap();
        assert_eq!(switched.session_id(), first.session_id());
        {
            let starts = starts.lock().unwrap();
            assert_eq!(starts[1], (SessionStartReason::New, Some(parent.clone())));
            assert_eq!(
                starts[2],
                (SessionStartReason::Resume, Some(child.session_path()))
            );
        }
        let empty = engine.new_conversation_with_parent(None, Some(String::new()), None);
        assert_eq!(empty.parent_session(), None);
    }

    #[test]
    fn prompt_history_records_every_submitted_line() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let conv = engine.new_conversation(None);
        conv.push_message_for_test(AgentMessage::Llm(Message::user_text("hi")));
        conv.push_message_for_test(AgentMessage::Llm(Message::Assistant(AssistantMessage {
            stop_reason: StopReason::Stop,
            ..Default::default()
        })));
        // Without a header history, user messages are the history.
        assert_eq!(conv.prompt_history(), ["hi"]);
        conv.record_prompt("hi").unwrap();
        conv.record_prompt("/name demo").unwrap();
        conv.record_prompt("!ls").unwrap();
        assert_eq!(conv.prompt_history(), ["!ls", "/name demo", "hi"]);
        let reopened = engine.open_conversation(&conv.session_path()).unwrap();
        assert_eq!(reopened.prompt_history(), ["!ls", "/name demo", "hi"]);
        engine
            .update_settings(|s| {
                s.raw_mut()
                    .insert("terminal".into(), json!({"promptHistoryLimit": 2}));
            })
            .unwrap();
        reopened.record_prompt("next").unwrap();
        assert_eq!(reopened.prompt_history(), ["next", "!ls"]);
    }

    #[test]
    fn changeset_provenance_survives_queue_number_reuse() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let store = crate::activity::ActivityStore::decisions(&home);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..2 {
            let engine = Engine::builder(home.clone(), dir.path())
                .mutation_policy(MutationPolicy::Queue)
                .build()
                .unwrap();
            let conv = engine.new_conversation(None);
            let session = conv.session_id();
            let reviews = &engine.inner.reviews;
            let queue = engine.mutation_queue();
            reviews.begin(&session, None, None);
            let ctx = engine
                .tool_environment(None)
                .context(dir.path())
                .with_session(Some(&session))
                .with_call_id("write-1");
            engine.block_on(engine.tools().execute(
                "write",
                serde_json::json!({"path":"chapter.md","content":"text"}),
                ctx,
            ));
            let id = "mutation-1";
            reviews
                .track(Some(store.clone()), dir.path(), queue, &session, None, id)
                .unwrap();
            reviews.finish(&session, conv.leaf_id().as_deref());
            let snapshot = store.snapshot(None).unwrap();
            let owner: crate::decisions::DecisionOwner =
                serde_json::from_str(&snapshot.live[0].session).unwrap();
            assert_eq!(owner.request, id);
            assert!(engine.issued_decision(&owner));
            assert!(!crate::decisions::Reviews::default().issued(&owner));
            let legacy: crate::decisions::DecisionOwner = serde_json::from_value(
                serde_json::json!({"request":id,"session":session,"run":owner.run,"version":owner.version})
            ).unwrap();
            assert!(!engine.issued_decision(&legacy));
            assert!(seen.insert(owner.changeset_id.clone()));
            let task = conv.execute_approved_mutation(id).unwrap();
            let out = engine.block_on(task).unwrap();
            assert!(!out.is_error, "{}", out.text_content());
            let (change, checkpoint) = queue.checkpoint_ids(id).unwrap();
            assert_eq!(change, owner.changeset_id);
            assert!(seen.insert(checkpoint.clone()));
            engine
                .block_on(conv.undo_change(id.into()).unwrap())
                .unwrap()
                .unwrap();
            assert!(queue.checkpoint_ids(id).is_none());
            assert!(engine.issued_decision(&owner));
            assert!(!dir.path().join("chapter.md").exists());
            let manifests = std::fs::read_dir(home.root().join("activity/checkpoints"))
                .unwrap()
                .flat_map(|root| std::fs::read_dir(root.unwrap().path()).unwrap())
                .map(|entry| entry.unwrap().path().join(id).join("manifest.json"));
            assert!(manifests.into_iter().any(|file| {
                let saved: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
                saved["changeset_id"] == change
                    && saved["checkpoint_id"] == checkpoint
                    && saved["complete"] == true
            }));
        }
    }

    #[test]
    fn session_approval_rechecks_owner_and_current_tool_selection() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::builder(AgentHome::new(dir.path().join("home")), dir.path())
            .mutation_policy(MutationPolicy::Queue)
            .build()
            .unwrap();
        let owner = engine.new_conversation(None);
        let other = engine.new_conversation(None);
        let ctx = engine
            .tool_environment(None)
            .context(dir.path())
            .with_session(Some(&owner.session_id()));
        let result = engine.block_on(engine.tools().execute(
            "write",
            serde_json::json!({"path":"notes","content":"ok"}),
            ctx,
        ));
        assert_eq!(result.details.unwrap()["status"], "pending_approval");
        assert!(other.execute_approved_mutation("mutation-1").is_err());
        assert!(engine.execute_approved_mutation("mutation-1").is_err());
        owner.set_tool_enabled("write", false).unwrap();
        assert!(owner.execute_approved_mutation("mutation-1").is_err());
        assert!(!dir.path().join("notes").exists());
        owner.set_tool_enabled("write", true).unwrap();
        let task = owner.execute_approved_mutation("mutation-1").unwrap();
        assert!(owner.execute_approved_mutation("mutation-1").is_err());
        let output = engine.block_on(task).unwrap();
        assert!(!output.is_error, "{}", output.text_content());
    }

    #[test]
    fn approval_rechecks_project_and_tool_after_waiting_for_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let engine = Engine::builder(AgentHome::new(dir.path().join("home")), &root)
            .mutation_policy(MutationPolicy::Queue)
            .build()
            .unwrap();
        let conversation = engine.new_conversation(None);
        let session = conversation.session_id();
        let queue = engine.mutation_queue();
        for (id, replace) in [("mutation-1", false), ("mutation-2", true)] {
            if replace && crate::projects::directory_marker(&root).is_none() {
                continue;
            }
            engine.reviews().begin(&session, None, None);
            let ctx = engine
                .tool_environment(None)
                .context(&root)
                .with_session(Some(&session))
                .with_call_id(id);
            let output = engine.block_on(engine.tools().execute(
                "write",
                json!({"path":id,"content":"reviewed"}),
                ctx,
            ));
            assert_eq!(output.details.unwrap()["status"], "pending_approval");
            engine
                .reviews()
                .track(None, &root, queue, &session, None, id)
                .unwrap();
            engine
                .reviews()
                .finish(&session, conversation.leaf_id().as_deref());
            assert!(queue.approve(id).is_none());
            let pending = queue.find(id).unwrap();
            // Dropped requests must release their registry slot and allow a retry.
            drop(engine.reviews().authorize(&conversation, &pending).unwrap());
            let guard = engine.block_on(queue.hold_commit());
            let task = conversation.execute_approved_mutation(id).unwrap();
            if replace {
                std::fs::rename(&root, dir.path().join("old")).unwrap();
                std::fs::create_dir(&root).unwrap();
            } else {
                conversation.set_tool_enabled("write", false).unwrap();
            }
            drop(guard);
            let result = engine.block_on(task).unwrap();
            assert!(
                result.is_error && result.text_content().contains("Approval expired"),
                "{}",
                result.text_content()
            );
            assert!(!root.join(id).exists());
            assert!(!queue.is_approved(id));
            conversation.set_tool_enabled("write", true).unwrap();
        }
    }

    #[test]
    fn desktop_successor_closes_only_superseded_pending_reviews() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        std::fs::create_dir_all(home.root()).unwrap();
        std::fs::write(home.settings_path(), json!({"ollama":{"instances":[{"id":"local","baseUrl":"http://127.0.0.1:1","enabled":true}]}}).to_string()).unwrap();
        let store = crate::activity::ActivityStore::decisions(&home);
        let engine = Engine::builder(home.clone(), &root)
            .desktop_activity(true)
            .mutation_policy(MutationPolicy::Queue)
            .build()
            .unwrap();
        let first = engine.new_conversation(Some(ModelRef::new("ollama:local", "mock")));
        let second = engine.new_conversation(first.model());
        let queue = engine.mutation_queue();
        let reviews = engine.reviews();
        for conv in [&first, &second] {
            let session = conv.session_id();
            reviews.begin(&session, None, None);
            for name in ["proposal", "checkpoint"] {
                let ctx = engine
                    .tool_environment(None)
                    .context(&root)
                    .with_session(Some(&session))
                    .with_call_id(name);
                let result = engine.block_on(engine.tools().execute(
                    "write",
                    json!({"path":format!("{session}-{name}"),"content":"reviewed"}),
                    ctx,
                ));
                let id = result.details.unwrap()["mutation_id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                reviews
                    .track(
                        Some(store.clone()),
                        &root,
                        queue,
                        &session,
                        conv.model(),
                        &id,
                    )
                    .unwrap();
            }
            reviews.finish(&session, conv.leaf_id().as_deref());
        }
        let applied = first.applied_changes();
        assert!(applied.is_empty());
        let output = engine
            .block_on(first.execute_approved_mutation("mutation-2").unwrap())
            .unwrap();
        assert!(!output.is_error);
        assert!(first.is_current_change("mutation-2"));
        let live = || store.snapshot(None).unwrap().live.len();
        assert_eq!(live(), 3);
        let runs = crate::activity::ActivityStore::new(&home);
        let held: Vec<_> = (0..8)
            .map(|n| runs.admit_prompt(&root, &n.to_string()).unwrap())
            .collect();
        first.lock().length_continuation = 2;
        let blocked = first.prompt("must be rejected", vec![]).unwrap();
        while blocked.recv_blocking().is_ok() {}
        assert_eq!(first.lock().length_continuation, 2);
        assert_eq!(live(), 3);
        assert!(queue.find("mutation-1").is_some());
        assert!(first.is_current_change("mutation-2"));
        drop(held);
        // The new manual run supersedes the prior identity even though the
        // empty conversation has nothing to compact.
        let compact = first.compact(None).unwrap();
        while compact.recv_blocking().is_ok() {}
        assert_eq!(live(), 2);
        assert!(queue.find("mutation-1").is_none());
        assert!(queue.find("mutation-3").is_some());
        assert!(queue.find("mutation-4").is_some());
        assert!(!first.is_current_change("mutation-2"));
        engine
            .block_on(first.undo_change("mutation-2".into()).unwrap())
            .unwrap()
            .unwrap();
        assert!(
            !root
                .join(format!("{}-checkpoint", first.session_id()))
                .exists()
        );
    }

    #[test]
    fn changed_checkpoint_during_prompt_preparation_preserves_the_requesting_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        std::fs::create_dir_all(home.root()).unwrap();
        std::fs::write(home.settings_path(), json!({"ollama":{"instances":[{"id":"local","baseUrl":"http://127.0.0.1:1","enabled":true}]}}).to_string()).unwrap();
        let engine = Engine::builder(home, &root)
            .desktop_activity(true)
            .mutation_policy(MutationPolicy::Queue)
            .build()
            .unwrap();
        let conversation = engine.new_conversation(Some(ModelRef::new("ollama:local", "mock")));
        let session = conversation.session_id();
        let queue = engine.mutation_queue();
        let reviews = engine.reviews();
        reviews.begin(&session, None, None);
        let ctx = engine
            .tool_environment(None)
            .context(&root)
            .with_session(Some(&session))
            .with_call_id("write-1");
        let output = engine.block_on(engine.tools().execute(
            "write",
            json!({"path":"draft.md","content":"reviewed"}),
            ctx,
        ));
        let id = output.details.unwrap()["mutation_id"]
            .as_str()
            .unwrap()
            .to_owned();
        reviews
            .track(None, &root, queue, &session, conversation.model(), &id)
            .unwrap();
        reviews.finish(&session, conversation.leaf_id().as_deref());
        let applied = engine
            .block_on(conversation.execute_approved_mutation(&id).unwrap())
            .unwrap();
        assert!(!applied.is_error);
        let path = root.join("draft.md");
        engine
            .hooks()
            .add_before_agent_start(Arc::new(move |_: &BeforeAgentStartEvent| {
                std::fs::write(&path, "concurrent change").unwrap();
                None
            }));
        let events = engine
            .block_on(conversation.continue_after_change(&id))
            .unwrap();
        let mut failed = false;
        while let Ok(event) = events.recv_blocking() {
            assert!(!matches!(event, AgentEvent::AgentStart));
            if let AgentEvent::Warning(warning) = event {
                failed |= warning.contains("changed after commit");
            }
        }
        assert!(failed);
        assert!(!conversation.is_running());
        reviews.validate(&conversation, queue, &id, None).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("draft.md")).unwrap(),
            "concurrent change"
        );
    }

    #[test]
    fn stale_run_cannot_approve_or_continue_and_recovery_never_replays() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let store = crate::activity::ActivityStore::decisions(&home);
        let session;
        {
            let engine = Engine::builder(home.clone(), dir.path())
                .mutation_policy(MutationPolicy::Queue)
                .build()
                .unwrap();
            let conv = engine.new_conversation(None);
            session = conv.session_id();
            let reviews = &engine.inner.reviews;
            let queue = engine.mutation_queue();
            reviews.begin(&session, None, None);
            for id in ["mutation-1", "mutation-2"] {
                let ctx = engine
                    .tool_environment(None)
                    .context(dir.path())
                    .with_session(Some(&session))
                    .with_call_id(id);
                engine.block_on(engine.tools().execute(
                    "write",
                    serde_json::json!({"path":id,"content":"private draft"}),
                    ctx,
                ));
                reviews
                    .track(Some(store.clone()), dir.path(), queue, &session, None, id)
                    .unwrap();
            }
            reviews.finish(&session, conv.leaf_id().as_deref());
            assert!(store.recover().unwrap().is_empty());
            let mut altered = queue.find("mutation-1").unwrap();
            altered.arguments["content"] = serde_json::json!("altered");
            assert!(
                reviews
                    .validate(&conv, queue, "mutation-1", Some(&altered))
                    .is_err()
            );
            let task = conv.execute_approved_mutation("mutation-1").unwrap();
            let output = engine.block_on(task).unwrap();
            assert!(!output.is_error, "{}", output.text_content());
            std::fs::write(dir.path().join("mutation-1"), "external edit").unwrap();
            let error = engine
                .block_on(conv.continue_after_change("mutation-1"))
                .unwrap_err();
            assert!(error.to_string().contains("changed after commit"));
            reviews.begin(&session, None, None);
            assert!(conv.execute_approved_mutation("mutation-2").is_err());
            assert!(reviews.validate(&conv, queue, "mutation-1", None).is_err());
        }
        let recovered = store.recover().unwrap();
        assert_eq!(recovered.len(), 1);
        let owner: crate::decisions::DecisionOwner =
            serde_json::from_str(&recovered[0].session).unwrap();
        assert_eq!(owner.session, session);
        assert_eq!(owner.request, "mutation-2");
        assert!(!recovered[0].session.contains("private draft"));
        assert!(!dir.path().join("mutation-2").exists());
    }

    #[test]
    fn conversation_requires_model_and_key() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let conv = engine.new_conversation(None);
        assert!(
            conv.prompt("hi", vec![])
                .unwrap_err()
                .to_string()
                .contains("No model selected")
        );
        conv.set_model(ModelRef::new("nope", "m"));
        assert!(
            conv.prompt("hi", vec![])
                .unwrap_err()
                .to_string()
                .contains("Unknown provider")
        );
        assert!(conv.prompt("  ", vec![]).is_err());
        assert!(!conv.is_running());
        assert!(conv.compact(None).is_err());
    }

    #[test]
    fn thinking_levels_round_trip_through_sessions() {
        for level in ThinkingLevel::ALL {
            assert_eq!(ThinkingLevel::parse(level.as_str()), Some(level));
        }
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let conv = engine.new_conversation(None);
        conv.set_thinking(ThinkingLevel::XHigh);
        let path = conv.session_path();
        conv.push_message_for_test(AgentMessage::Llm(Message::user_text("hi")));
        conv.push_message_for_test(AgentMessage::Llm(Message::Assistant(AssistantMessage {
            stop_reason: StopReason::Stop,
            ..Default::default()
        })));
        let reopened = engine.open_conversation(&path).unwrap();
        assert_eq!(reopened.thinking(), ThinkingLevel::XHigh);
    }

    #[test]
    fn advertised_thinking_applies_until_a_thread_has_an_explicit_choice() {
        use ThinkingLevel::{High, Low, Medium, Off};
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let engine = Engine::new(home.clone(), dir.path()).unwrap();
        engine.set_runtime_api_key("openrouter", "test-key");
        let first = ModelRef::new("openrouter", "test/default-on");
        let second = ModelRef::new("openrouter", "test/default-off");
        let conversation = engine.new_conversation(Some(first.clone()));
        assert_eq!(conversation.thinking(), ThinkingLevel::Default);

        let catalog = crate::catalog::openrouter::catalog_from_response(&json!({"data": [
            {"id": first.id, "reasoning": {
                "mandatory": false, "default_enabled": true, "default_effort": "high",
                "supported_efforts": ["high", "medium", "low", "none"]
            }},
            {"id": second.id, "reasoning": {
                "mandatory": false, "default_enabled": false, "default_effort": "medium",
                "supported_efforts": ["high", "medium", "low", "none"]
            }}
        ]}))
        .unwrap();
        crate::catalog::openrouter::save_cache(&home, &catalog).unwrap();
        assert_eq!(conversation.thinking(), High);
        conversation.set_model(second.clone());
        assert_eq!(conversation.thinking(), Off);
        assert_eq!(conversation.session_context_settings().1, "automatic");

        // Choosing the effective value explicitly must still be recorded.
        conversation.set_thinking(Off);
        conversation.set_model(first.clone());
        assert_eq!(conversation.thinking(), Off);
        conversation.push_message_for_test(AgentMessage::Llm(Message::user_text("hi")));
        conversation.push_message_for_test(AgentMessage::Llm(Message::Assistant(
            AssistantMessage {
                provider: first.provider.clone(),
                model: first.id.clone(),
                ..Default::default()
            },
        )));
        let reopened = engine
            .open_conversation(&conversation.session_path())
            .unwrap();
        assert_eq!(reopened.thinking(), Off);
        assert_eq!(reopened.session_context_settings().1, "off");

        engine
            .update_settings(|settings| {
                settings
                    .raw_mut()
                    .insert("defaultThinkingLevel".into(), json!("medium"));
            })
            .unwrap();
        let fresh = engine.new_conversation(Some(first));
        assert_eq!(fresh.thinking(), Medium);
        fresh.set_thinking(Low);
        assert_eq!(fresh.thinking(), Low);
        assert_eq!(reopened.thinking(), Off);
    }

    #[test]
    fn usage_follows_tree_navigation_and_lifecycle_hooks_fire() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let selected = Arc::new(Mutex::new(Vec::new()));
        let log = selected.clone();
        engine
            .hooks()
            .add_model_select(Arc::new(move |e: &ModelSelectEvent| {
                log.lock()
                    .unwrap()
                    .push(format!("{}:{}", e.model, e.source));
            }));
        let log = selected.clone();
        engine
            .hooks()
            .add_thinking_level_select(Arc::new(move |e: &ThinkingLevelSelectEvent| {
                log.lock()
                    .unwrap()
                    .push(format!("{}<-{}", e.level, e.previous));
            }));
        let conv = engine.new_conversation(None);
        conv.set_model(ModelRef::new("p", "m"));
        conv.set_thinking(ThinkingLevel::Minimal);
        assert_eq!(*selected.lock().unwrap(), ["p/m:set", "minimal<-off"]);

        let assistant = |tokens: u64| {
            AgentMessage::Llm(Message::Assistant(AssistantMessage {
                usage: Usage {
                    input_tokens: tokens,
                    output_tokens: 1,
                    ..Default::default()
                },
                stop_reason: StopReason::Stop,
                ..Default::default()
            }))
        };
        conv.push_message_for_test(AgentMessage::Llm(Message::user_text("one")));
        conv.push_message_for_test(assistant(10));
        let first_leaf = conv.leaf_id().unwrap();
        conv.push_message_for_test(AgentMessage::Llm(Message::user_text("two")));
        conv.push_message_for_test(assistant(100));
        // `push_message_for_test` bypasses run accounting; navigation rebuilds it.
        let nav = engine
            .block_on(conv.navigate_tree(&first_leaf, NavigateOptions::default()))
            .unwrap()
            .unwrap();
        assert!(!nav.cancelled);
        assert_eq!(conv.usage().input_tokens, 10);

        engine
            .hooks()
            .add_session_before_tree(Arc::new(|_e: &SessionBeforeTreeEvent| {
                Some(crate::harness::hooks::BeforeTreeResult {
                    cancel: true,
                    ..Default::default()
                })
            }));
        let root = conv.entries()[0].id.clone();
        let nav = engine
            .block_on(conv.navigate_tree(&root, NavigateOptions::default()))
            .unwrap()
            .unwrap();
        assert!(nav.cancelled);
        assert!(!conv.is_running());
        assert_eq!(conv.leaf_id().as_deref(), Some(first_leaf.as_str()));
    }

    #[test]
    fn api_keys_persist_and_enable_providers() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path().join("home"));
        let engine = Engine::new(home.clone(), dir.path()).unwrap();
        engine.set_api_key("anthropic", "sk-ant-test").unwrap();
        assert!(engine.provider("anthropic").unwrap().is_ready());
        engine
            .set_default_model(&ModelRef::new("anthropic", "claude-test"))
            .unwrap();
        let again = Engine::new(home, dir.path()).unwrap();
        assert_eq!(
            again.default_model(),
            Some(ModelRef::new("anthropic", "claude-test"))
        );
        again.set_api_key("anthropic", "").unwrap();
        assert!(!again.has_stored_api_key("anthropic"));
    }

    #[test]
    fn metadata_tools_and_goals_persist() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::new(AgentHome::new(dir.path().join("home")), dir.path()).unwrap();
        let conv = engine.new_conversation(Some(ModelRef::new("ollama", "m")));
        assert!(conv.set_active_tools(&["nope".into()]).is_err());
        conv.set_active_tools(&["read".into(), "grep".into(), "read".into()])
            .unwrap();
        assert_eq!(conv.active_tools(), ["read", "grep"]);
        conv.set_name("  Named ").unwrap();
        assert_eq!(conv.name().as_deref(), Some("Named"));
        conv.set_thinking(ThinkingLevel::High);
        let (out, rx) = conv.goal_command("pause").unwrap();
        assert_eq!(out.lines, ["No active goal to pause."]);
        assert!(rx.is_none());
        {
            let mut cell = conv.goal.lock().unwrap();
            cell.goal = Some(Goal::new("finish", Some(1_000)));
        }
        conv.persist_goal(conv.goal().as_ref()).unwrap();
        // Force the file to be written (sessions persist once an assistant replies).
        {
            let mut s = conv.lock();
            s.session
                .append_message(&AgentMessage::Llm(Message::Assistant(AssistantMessage {
                    provider: "ollama".into(),
                    model: "m".into(),
                    ..Default::default()
                })))
                .unwrap();
        }
        let label_target = conv.leaf_id().unwrap();
        conv.set_label(&label_target, Some("here")).unwrap();
        let reopened = engine.open_conversation(&conv.session_path()).unwrap();
        assert_eq!(reopened.active_tools(), ["read", "grep"]);
        assert_eq!(reopened.name().as_deref(), Some("Named"));
        assert_eq!(reopened.thinking(), ThinkingLevel::High);
        assert_eq!(reopened.goal().unwrap().objective, "finish");
        assert_eq!(reopened.label(&label_target).as_deref(), Some("here"));
        let registry = reopened.tool_registry(&reopened.lock());
        let names: Vec<_> = registry.iter().map(|t| t.name()).collect();
        assert_eq!(names, ["read", "grep", "update_goal"]);
        assert_eq!(engine.sessions().len(), 1);
        assert_eq!(engine.sessions()[0].title, "Named");
    }
}
