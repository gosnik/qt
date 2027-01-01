//! [`Runtime`]: the built engine plus every subsystem handle.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::Value;

use qt_core::config::AgentHome;
use qt_core::engine::{Conversation, Engine, ModelRefresh};
use qt_core::harness::Hooks;
use qt_core::harness::hooks::ModelSelectEvent;
use qt_core::local_models::{LocalModels, LocalModelsBackend};
use qt_core::migrations::{StartupMigrationResult, run_startup_migrations};
use qt_core::model_scope::ScopedModel;
use qt_core::policy::WorkspacePolicy;
use qt_core::projects::ProjectStore;
use qt_core::provider::{ModelInfo, ModelRef, ThinkingLevel};
use qt_core::resources::ResourceOptions;
use qt_core::settings_layers::LayeredSettings;
use qt_core::ssh::SshWorkspace;
use qt_core::tools::{Tool, ToolRegistry};
use qt_extensions::{ConversationHost, DiscoveryOptions, ExtensionUi, Extensions, SandboxPolicy};
use qt_index::{BackgroundService, IndexManager, index_tools};
use qt_llama::LlamaProviderBackend;
use qt_mcp::McpManager;
use qt_memory::code::CodeSnapshotProvider;
use qt_memory::settings::{MemorySettings, resolve_memory_settings};

use crate::code::IndexCodeSnapshots;
use crate::extensions::{ExtensionProviderBackend, extension_infos, extension_slash_commands};
use crate::mcp::{EngineSamplingHandler, McpToolSource, build_manager};
use crate::memory::{
    MemoryInputs, MemorySubsystem, apply_child_llama_overrides, dense_embedder, memory_child_task,
    resolve_memory_task_models,
};
use crate::options::{RunMode, RuntimeOptions, resolve_model_argument};
use crate::subagents::{RunSink, SubagentSubsystem};

/// Where the archived binary read `/changelog` from (relative to the cwd).
const CHANGELOG_PATH: &str = "reference/pi/packages/coding-agent/CHANGELOG.md";

/// The changelog shown by `/changelog`: `reference/pi/packages/coding-agent/
/// CHANGELOG.md` under `cwd`, as the archived binary read it.
pub fn changelog_markdown(cwd: &Path) -> Option<String> {
    std::fs::read_to_string(cwd.join(CHANGELOG_PATH)).ok()
}

/// How [`Runtime::attach`] binds a conversation.
#[derive(Clone, Default)]
pub struct AttachOptions {
    /// Receives the event streams of runs that extensions or worker
    /// completions start in this conversation.
    pub run_sink: Option<RunSink>,
    /// Deliver persistent-worker completions as follow-ups automatically
    /// (interactive). Print / JSON modes poll the coordinator instead.
    pub deliver_subagent_events: bool,
}

struct Inner {
    graphs: OnceLock<crate::workspace_graph::GraphHost>,
    graph_queue: Arc<tokio::sync::Semaphore>,
    engine: Engine,
    options: RuntimeOptions,
    home: AgentHome,
    migrations: StartupMigrationResult,
    llama: Arc<LlamaProviderBackend>,
    local_models: LocalModels,
    index: Arc<IndexManager>,
    index_service: Arc<BackgroundService>,
    code: Arc<IndexCodeSnapshots>,
    mcp: Option<Arc<McpManager>>,
    mcp_connected: AtomicBool,
    mcp_start: Mutex<Option<tokio::task::JoinHandle<()>>>,
    memory: Option<Arc<MemorySubsystem>>,
    memory_settings: MemorySettings,
    memory_error: Option<String>,
    extensions: Extensions,
    subagents: SubagentSubsystem,
    diagnostics: Mutex<Vec<String>>,
    extra_messages: Vec<String>,
    selected: Option<(ModelRef, Option<ThinkingLevel>)>,
    scope: Vec<ScopedModel>,
    active: Arc<Mutex<Option<Conversation>>>,
    current_model: Arc<Mutex<Option<ModelRef>>>,
    refresh: Mutex<Option<ModelRefresh>>,
    background: AtomicBool,
    /// Interactive: apply `--model` / `--thinking` to the conversations the
    /// window creates until the first run starts.
    startup_selection_pending: AtomicBool,
    /// Where interactive conversations send runs that extensions or worker
    /// completions start (the GUI transcript).
    run_sink: Mutex<Option<RunSink>>,
    /// Like `run_sink`, told which conversation (session id) the run
    /// belongs to (the desktop app keeps several threads alive).
    session_run_sink: Mutex<Option<SessionRunSink>>,
    /// Extension host of every bound conversation.
    hosts: Arc<crate::thread_hosts::ThreadHosts>,
    /// The shown conversation shut down; released at the next attach.
    ended_shown: Mutex<Option<String>>,
}

/// Receives runs that extensions or worker completions start, with the
/// session id of the conversation they run in.
pub type SessionRunSink =
    Arc<dyn Fn(String, async_channel::Receiver<qt_core::AgentEvent>) + Send + Sync>;

/// A built qt runtime. Cheap to clone.
#[derive(Clone)]
pub struct Runtime {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("cwd", &self.inner.engine.cwd())
            .field("mode", &self.inner.options.mode)
            .finish_non_exhaustive()
    }
}

fn child_executable(options: &RuntimeOptions) -> PathBuf {
    options
        .child_executable
        .clone()
        .unwrap_or_else(qt_subagents::runner::resolve_child_executable)
}

/// Resolve a bare `--model` id against the live listing of the local
/// (Ollama) providers: an exact, case-insensitive id match.
fn resolve_local_model(engine: &Engine, model: &str) -> Option<(ModelRef, Option<ThinkingLevel>)> {
    let listing = engine.block_on(engine.list_local_models()).ok()?;
    let argument = crate::options::parse_model_argument(None, model, |_| false);
    let lookup = |id: &str| {
        listing.iter().find_map(|(_, result)| {
            result
                .as_ref()
                .ok()?
                .iter()
                .find(|m| m.id.eq_ignore_ascii_case(id))
                .map(|m| m.model_ref())
        })
    };
    // `qwen3.5:9b` is an id, not `qwen3.5` with a thinking suffix.
    lookup(model.trim())
        .map(|found| (found, None))
        .or_else(|| lookup(&argument.model).map(|found| (found, argument.thinking)))
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        let v = v.trim().to_ascii_lowercase();
        !v.is_empty() && !matches!(v.as_str(), "0" | "false" | "no" | "off")
    })
}

impl Runtime {
    /// Build the engine and every subsystem.
    pub fn build(options: RuntimeOptions) -> Result<Self> {
        let home = options
            .agent_home
            .clone()
            .map(AgentHome::new)
            .unwrap_or_else(AgentHome::from_env);
        let cwd = options
            .cwd
            .canonicalize()
            .unwrap_or_else(|_| options.cwd.clone());
        let projects = ProjectStore::new(&home);
        let ssh_project = projects.project(&cwd).and_then(|p| p.ssh);
        if ssh_project.is_none() && projects.is_ssh_state_path(&cwd) {
            bail!("This SSH workspace has no saved project configuration");
        }
        if let Some(project) = &ssh_project {
            project.validate()?;
            if options.offline {
                bail!("SSH projects require a network connection");
            }
        }
        let remote = ssh_project.is_some();
        let migrations = if options.startup_migrations && !remote {
            run_startup_migrations(&cwd, &home)
        } else {
            StartupMigrationResult::default()
        };
        let mut diagnostics: Vec<String> = Vec::new();
        let layered = if remote {
            LayeredSettings::load_global(&home)
        } else {
            LayeredSettings::load(&home, &cwd)
        };
        let effective = layered.effective();
        let workspace_root = if remote {
            cwd.clone()
        } else {
            WorkspacePolicy::from_settings(
                &cwd,
                layered.global.raw(),
                (!layered.project.is_empty()).then_some(&layered.project),
            )
            .map(|p| p.root().to_path_buf())
            .unwrap_or_else(|_| cwd.clone())
        };
        let engine_cell = Arc::new(OnceLock::new());
        let hooks = Hooks::new();
        let current_model: Arc<Mutex<Option<ModelRef>>> = Arc::new(Mutex::new(None));
        let tracked = current_model.clone();
        hooks.add_model_select(Arc::new(move |e: &ModelSelectEvent| {
            *tracked.lock().expect("model lock") = Some(e.model.clone());
        }));

        // Extensions first: their hooks see `resources_discover` at startup.
        let extensions = Extensions::load(DiscoveryOptions {
            cwd: cwd.clone(),
            workspace_root: Some(workspace_root.clone()),
            agent_home: home.root().to_path_buf(),
            cli_paths: if remote {
                Vec::new()
            } else {
                options.extensions.clone()
            },
            include_discovered: !options.no_extensions && !remote,
            policy: SandboxPolicy::default(),
        });
        diagnostics.extend(extensions.diagnostics());
        let rest = extensions
            .apply_cli_flags(&options.extension_flags)
            .map_err(|e| anyhow!(e))?;
        if let Some(flag) = rest.iter().find(|a| a.starts_with('-')) {
            let name = flag.split('=').next().unwrap_or(flag);
            bail!("Unknown option: {name}");
        }
        // Values the CLI parser attached to what turned out to be boolean
        // extension flags are messages after all.
        let extra_messages = rest;
        extensions.install_hooks(&hooks);

        // llama.cpp, with the archived overrides inside memory children.
        let child_task = memory_child_task();
        let force_cpu = env_flag("QT_MEMORY_FORCE_CPU");
        let mut llama = LlamaProviderBackend::new(home.clone());
        if child_task.is_some() || force_cpu {
            llama = llama.with_settings_override(Arc::new(move |s| {
                apply_child_llama_overrides(s, child_task, force_cpu)
            }));
        }
        let llama = Arc::new(llama);
        // Supervised Strata / llama-server / speech workers (`localModels`).
        let local_models = LocalModels::default();
        let local_backend = Arc::new(LocalModelsBackend::new(local_models.clone(), home.clone()));
        if !options.discover_local_models.is_empty() {
            let roots: Vec<PathBuf> = options
                .discover_local_models
                .iter()
                .map(|p| {
                    if p.is_absolute() {
                        p.clone()
                    } else {
                        cwd.join(p)
                    }
                })
                .collect();
            let (_, notes) = llama.discover_and_register(&effective, &cwd, &roots);
            diagnostics.extend(notes);
        }

        // Detect books before starting code scans. In particular, opening a
        // manuscript should never generate a compile_commands.json beside it.
        let novel = !remote
            && child_task.is_none()
            && cwd.join("novel.json").is_file()
            && match qt_novel::Book::load(&cwd) {
                Ok(_) => true,
                Err(err) => {
                    diagnostics.push(format!("Could not open novel.json: {err:#}"));
                    // A damaged manuscript should retain its read-only tool policy.
                    cwd.join("manuscript").is_dir()
                }
            };
        // Project index: background scans only for interactive use.
        let index = Arc::new(IndexManager::new(home.root()));
        let index_service = if options.mode.is_interactive() && !novel && !remote {
            match index.start(&workspace_root) {
                Ok(service) => service,
                Err(e) => {
                    diagnostics.push(format!("index service could not start: {e}"));
                    index.service_for(&workspace_root)
                }
            }
        } else {
            index.service_for(&workspace_root)
        };
        let code = Arc::new(IndexCodeSnapshots::new(index_service.clone()));
        let child_exe = child_executable(&options);

        // Memory.
        let memory_settings = match resolve_memory_settings(
            &Value::Object(layered.global.raw().clone()),
            (!layered.project.is_empty())
                .then(|| Value::Object(layered.project.clone()))
                .as_ref(),
        ) {
            Ok(s) => s,
            Err(e) => {
                diagnostics.push(format!("memory settings ignored: {e}"));
                MemorySettings::default()
            }
        };
        let mut memory_error = None;
        let memory =
            if memory_settings.enabled && !options.no_memory && child_task.is_none() && !remote {
                let llama_settings = llama.effective_settings(&effective);
                let plan = resolve_memory_task_models(&llama_settings, &cwd, home.root());
                let inputs = MemoryInputs {
                    agent_home: home.root().to_path_buf(),
                    cwd: cwd.clone(),
                    plan,
                    code: (!novel).then(|| code.clone() as Arc<dyn CodeSnapshotProvider>),
                    embedder: dense_embedder(
                        &memory_settings,
                        &llama_settings,
                        llama.clone(),
                        effective.clone(),
                    ),
                    child_executable: Some(child_exe.clone()),
                    capture_hooks: None,
                    background_processing: true,
                };
                match MemorySubsystem::open(memory_settings.clone(), inputs) {
                    Ok(m) => {
                        diagnostics.extend(m.diagnostics().iter().cloned());
                        Some(Arc::new(m))
                    }
                    Err(e) if !memory_settings.prehandler.fail_open => {
                        bail!("unable to initialize built-in memory: {e}")
                    }
                    Err(e) => {
                        diagnostics.push(format!(
                            "built-in memory disabled after initialization error: {e}"
                        ));
                        memory_error = Some(e.to_string());
                        None
                    }
                }
            } else {
                None
            };

        // Built-in tools: the core set plus index, memory and subagent tools
        // (the archived registry), or only the restricted research tools in a
        // Dreaming research child.
        let subagents = SubagentSubsystem::new(home.root().to_path_buf(), Some(child_exe.clone()));
        let builtin = if child_task == Some(qt_memory::dreaming::ChildTask::DreamResearch) {
            qt_memory::research::research_registry()
        } else {
            let mut registry = ToolRegistry::builtin();
            for tool in index_tools(index.clone(), |_| true) {
                registry = registry.with(tool);
            }
            if let Some(memory) = &memory {
                for tool in qt_memory::tools::memory_tools(memory.runtime(), |_| true) {
                    registry = registry.with(tool);
                }
            }
            registry.with(subagents.tool())
        };

        // MCP.
        let mcp = if remote {
            None
        } else {
            match build_manager(
                layered.global.raw(),
                &layered.project,
                home.root(),
                &workspace_root,
            ) {
                Ok(m) => m,
                Err(e) => {
                    diagnostics.push(format!("MCP configuration ignored: {e}"));
                    None
                }
            }
        };
        if let Some(manager) = &mcp {
            manager.set_sampling_handler(Some(Arc::new(EngineSamplingHandler::new(
                engine_cell.clone(),
                current_model.clone(),
            ))));
        }

        let resource_options = ResourceOptions {
            skill_paths: options.skills.clone(),
            prompt_template_paths: options.prompt_templates.clone(),
            theme_paths: options.themes.clone(),
            no_skills: options.no_skills || remote,
            no_prompt_templates: options.no_prompt_templates || remote,
            no_themes: options.no_themes,
            system_prompt: options.system_prompt.clone(),
            append_system_prompt: options.append_system_prompt.clone(),
            ..ResourceOptions::new(&cwd)
        };
        // Skills, prompt templates and themes of installed packages.
        let package_root = workspace_root.clone();
        let package_home = home.root().to_path_buf();
        let switches = crate::package_resources::ResourceSwitches {
            skills: !options.no_skills && !remote,
            prompts: !options.no_prompt_templates && !remote,
            themes: !options.no_themes,
        };
        hooks.add_resources_discover(Arc::new(move |_: &qt_core::harness::hooks::ResourcesDiscoverEvent| {
            match crate::package_resources::package_resource_contributions(
                &package_root,
                &package_home,
                switches,
            ) {
                Ok(paths) => Some(paths),
                Err(e) => {
                    tracing::warn!(target: "qt_runtime::packages", "package resources ignored: {e}");
                    None
                }
            }
        }));
        let ext_for_tools = extensions.clone();
        let mut builder = Engine::builder(home.clone(), &cwd)
            .mutation_policy(if options.queue_mutations {
                qt_core::tools::MutationPolicy::Queue
            } else {
                qt_core::tools::MutationPolicy::Execute
            })
            .builtin_tools(builtin)
            .tool_source(Arc::new(move || ext_for_tools.tools()))
            .tool_selection(options.tool_selection())
            .provider_backend(llama.clone())
            .provider_backend(local_backend)
            .provider_backend(Arc::new(ExtensionProviderBackend::new(
                extensions.clone(),
                home.clone(),
                engine_cell.clone(),
            )))
            .hooks(hooks)
            .resource_options(resource_options)
            .no_context_files(options.no_context_files)
            .offline(options.offline)
            .session_dir(if remote {
                Some(cwd.join("sessions"))
            } else {
                options.session_dir.clone()
            })
            .ephemeral_sessions(options.no_session)
            .desktop_activity(options.desktop_activity)
            .startup_migrations(false);
        if let Some(project) = ssh_project {
            builder = builder.ssh_workspace(Arc::new(SshWorkspace::new(project)));
        }
        if let Some(manager) = &mcp {
            builder = builder.tool_source(Arc::new(McpToolSource(manager.clone())));
        }
        if let Some(web) = options.web.clone() {
            builder = builder.web_options(web);
        } else if child_task == Some(qt_memory::dreaming::ChildTask::DreamResearch)
            && let Some(source) = std::env::var_os("QT_MEMORY_RESEARCH_SOURCE")
        {
            match source.to_str() {
                Some("wikipedia-en") => {
                    builder = builder.web_options(qt_core::tools::WebOptions {
                        search_engine_url: qt_core::tools::WIKIPEDIA_SEARCH_URL.into(),
                        ..Default::default()
                    });
                }
                Some("duckduckgo") => {}
                _ => bail!("QT_MEMORY_RESEARCH_SOURCE must be duckduckgo or wikipedia-en"),
            }
        }
        if let Some(changelog) = changelog_markdown(&cwd) {
            builder = builder.changelog(changelog);
        }
        let engine = builder.build()?;
        if novel {
            crate::novel::activate(&engine);
        }
        let _ = engine_cell.set(engine.downgrade());
        diagnostics.extend(engine.settings_diagnostics());
        diagnostics.extend(llama.diagnostics());

        engine.set_extension_commands(extension_slash_commands(&extensions));
        engine.set_extensions_info(extension_infos(&extensions));
        let lister_engine = engine.downgrade();
        extensions.set_command_lister(Arc::new(move || {
            let Some(engine) = lister_engine.upgrade() else {
                return Vec::new();
            };
            engine
                .slash_commands()
                .commands
                .iter()
                .map(|c| {
                    (
                        c.name.clone(),
                        c.description.clone(),
                        c.source.as_str().to_string(),
                    )
                })
                .collect()
        }));

        let active: Arc<Mutex<Option<Conversation>>> = Arc::new(Mutex::new(None));
        if let Some(memory) = &memory {
            let memory = memory.clone();
            let active = active.clone();
            engine.set_memory_context(Some(Arc::new(move || {
                let conversation = active.lock().expect("active lock").clone();
                let messages = conversation
                    .map(|c| crate::memory::context_messages(&c.agent_messages()))
                    .unwrap_or_default();
                memory.context_lines(&messages)
            })));
        }

        if let Some(key) = options.api_key.as_deref().filter(|k| !k.is_empty()) {
            let provider = options
                .provider
                .clone()
                .or_else(|| {
                    options.model.as_deref().and_then(|m| {
                        crate::options::parse_model_argument(None, m, |p| engine.provider(p).is_some())
                            .provider
                    })
                })
                .context("--api-key requires a model to be specified via --model, --provider/--model, or --models")?;
            engine.set_runtime_api_key(&provider, key);
        }

        let mut providers = engine.providers();
        // Resolve explicit startup selections before the first picker refresh.
        let codex_requested = options
            .provider
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case("openai-codex"));
        let may_match_codex = |pattern: &str| {
            let pattern = pattern.to_ascii_lowercase();
            pattern.starts_with("openai-codex/")
                || pattern.starts_with("gpt-")
                || pattern.starts_with('*')
        };
        if !options.offline
            && !env_flag("PI_OFFLINE")
            && (codex_requested
                || (options.provider.is_none()
                    && options.model.as_deref().is_some_and(may_match_codex))
                || options
                    .models
                    .iter()
                    .any(|pattern| may_match_codex(pattern)))
            && let Some(codex) = providers.iter_mut().find(|p| {
                p.id == "openai-codex" && p.is_ready() && p.models.is_empty() && p.backend.is_none()
            })
        {
            match engine.block_on(engine.discover_codex_models()) {
                Ok(models) => codex.models = Arc::new(models),
                Err(error)
                    if codex_requested
                        && options.model.is_none()
                        && engine
                            .default_model()
                            .is_none_or(|m| m.provider != codex.id) =>
                {
                    return Err(error.context("Discovering OpenAI Codex models"));
                }
                Err(error) => diagnostics.push(format!("OpenAI Codex discovery failed: {error:#}")),
            }
        }
        let mut scope = Vec::new();
        if !options.models.is_empty() {
            let available: Vec<ModelInfo> = providers
                .iter()
                .filter(|p| p.is_ready())
                .flat_map(|p| p.models.iter().map(|m| ModelInfo::from_spec(&p.id, m)))
                .collect();
            let resolution = qt_core::model_scope::resolve_model_scope(&options.models, &available);
            diagnostics.extend(resolution.warnings);
            scope = resolution.models;
        }
        let selected = match options.model.as_deref() {
            Some(model) => Some(
                match resolve_model_argument(&providers, options.provider.as_deref(), model) {
                    Ok(selection) => selection,
                    // A bare id of a local (Ollama) model is only known once
                    // the instance has been listed.
                    Err(e) if options.provider.is_none() && !options.offline => {
                        resolve_local_model(&engine, model).ok_or_else(|| anyhow!(e))?
                    }
                    Err(e) => return Err(anyhow!(e)),
                },
            ),
            None => match options.provider.as_deref() {
                Some(provider) => {
                    let config = providers
                        .iter()
                        .find(|p| p.id.eq_ignore_ascii_case(provider))
                        .ok_or_else(|| anyhow!("unknown provider selection: {provider}"))?;
                    let default = engine
                        .default_model()
                        .filter(|m| m.provider == config.id)
                        .or_else(|| {
                            config
                                .models
                                .first()
                                .map(|m| ModelRef::new(config.id.clone(), m.id.clone()))
                        })
                        .ok_or_else(|| anyhow!("provider has no models: {provider}"))?;
                    Some((default, None))
                }
                None => scope.first().map(|s| (s.model.clone(), s.thinking)),
            },
        };

        let runtime = Runtime {
            inner: Arc::new(Inner {
                graphs: OnceLock::new(),
                graph_queue: Arc::new(tokio::sync::Semaphore::new(16)),
                engine,
                home,
                migrations,
                llama,
                local_models,
                index,
                index_service,
                code,
                mcp,
                mcp_connected: AtomicBool::new(false),
                mcp_start: Mutex::new(None),
                memory,
                memory_settings,
                memory_error,
                extensions,
                subagents,
                diagnostics: Mutex::new(diagnostics),
                extra_messages,
                selected,
                scope,
                active,
                current_model,
                refresh: Mutex::new(None),
                background: AtomicBool::new(false),
                startup_selection_pending: AtomicBool::new(options.mode.is_interactive()),
                run_sink: Mutex::new(None),
                session_run_sink: Mutex::new(None),
                hosts: Arc::default(),
                ended_shown: Mutex::new(None),
                options,
            }),
        };
        // A conversation that ended gives up its extension host, memory
        // bridge and subagent workers (the shown one keeps them).
        let weak = Arc::downgrade(&runtime.inner);
        runtime.inner.engine.hooks().add_session_listener(Arc::new(
            move |event: &qt_core::harness::SessionEvent| {
                if let qt_core::harness::SessionEvent::Shutdown { session_id, .. } = event
                    && let Some(inner) = weak.upgrade()
                {
                    Runtime { inner }.release_session(session_id);
                }
            },
        ));
        if runtime.inner.options.mode.is_interactive() {
            runtime.add_startup_warnings();
            // The desktop app creates conversations itself; bind each new one
            // (weakly, so the engine's hooks do not keep the runtime alive).
            let weak = Arc::downgrade(&runtime.inner);
            runtime
                .inner
                .engine
                .hooks()
                .add_conversation_listener(Arc::new(move |conversation: &Conversation| {
                    if let Some(inner) = weak.upgrade() {
                        let runtime = Runtime { inner };
                        let run_sink = runtime.sink_for(conversation);
                        if runtime
                            .inner
                            .startup_selection_pending
                            .load(Ordering::SeqCst)
                        {
                            runtime.apply_startup_selection(conversation);
                        }
                        runtime.attach(
                            conversation,
                            AttachOptions {
                                run_sink,
                                deliver_subagent_events: true,
                            },
                        );
                    }
                }));
            let weak = Arc::downgrade(&runtime.inner);
            runtime
                .inner
                .engine
                .hooks()
                .add_agent_event_listener(Arc::new(move |event: &qt_core::AgentEvent| {
                    if matches!(event, qt_core::AgentEvent::AgentStart)
                        && let Some(inner) = weak.upgrade()
                    {
                        inner
                            .startup_selection_pending
                            .store(false, Ordering::SeqCst);
                    }
                }));
        }
        Ok(runtime)
    }

    /// Interactive startup warnings (archived
    /// `collect_interactive_startup_diagnostics` and
    /// `make_anthropic_subscription_auth_warning`), unless `quietStartup` is
    /// set without `--verbose`.
    fn add_startup_warnings(&self) {
        let engine = &self.inner.engine;
        let quiet = engine
            .settings()
            .raw()
            .get("quietStartup")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if quiet && !self.inner.options.verbose {
            return;
        }
        let mut warnings = Vec::new();
        warnings.extend(crate::startup_warnings::package_update_warning(
            engine.workspace_policy().root(),
            self.inner.home.root(),
            self.inner.options.offline || engine.is_offline(),
        ));
        let auth = qt_core::config::AuthStore::load(&self.inner.home).unwrap_or_default();
        warnings.extend(
            crate::startup_warnings::anthropic_subscription_auth_warning(
                self.startup_model().as_ref(),
                &auth,
                qt_core::auth::env_api_key("anthropic").as_deref(),
            ),
        );
        let mut diagnostics = self.inner.diagnostics.lock().expect("diagnostics lock");
        for warning in warnings {
            crate::startup_warnings::push_unique(&mut diagnostics, warning);
        }
    }

    // ----- accessors ---------------------------------------------------------

    pub(crate) fn reserve_graph(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        self.inner.graph_queue.clone().try_acquire_owned().ok()
    }

    pub(crate) fn graph_host(&self, project: &str) -> Result<&crate::workspace_graph::GraphHost> {
        if self.inner.graphs.get().is_none() {
            let _ = self
                .inner
                .graphs
                .set(crate::workspace_graph::GraphHost::new(project)?);
        }
        self.inner
            .graphs
            .get()
            .context("graph registry unavailable")
    }

    pub fn engine(&self) -> &Engine {
        &self.inner.engine
    }
    pub fn options(&self) -> &RuntimeOptions {
        &self.inner.options
    }
    pub fn mode(&self) -> RunMode {
        self.inner.options.mode
    }
    pub fn agent_home(&self) -> &AgentHome {
        &self.inner.home
    }
    /// What the startup migrations changed.
    pub fn migration_result(&self) -> &StartupMigrationResult {
        &self.inner.migrations
    }
    /// The llama.cpp backend (`/llama` panel, model discovery).
    pub fn llama(&self) -> &Arc<LlamaProviderBackend> {
        &self.inner.llama
    }
    /// Supervisor of the `localModels` workers (the `local` provider and
    /// the `qt-cli serve` gateway).
    pub fn local_models(&self) -> &LocalModels {
        &self.inner.local_models
    }
    /// The project index manager (`/index` panel).
    pub fn index(&self) -> &Arc<IndexManager> {
        &self.inner.index
    }
    /// The index service of the workspace root.
    pub fn index_service(&self) -> &Arc<BackgroundService> {
        &self.inner.index_service
    }
    /// Code snapshots for memory code recall.
    pub fn code_snapshots(&self) -> Arc<dyn CodeSnapshotProvider> {
        self.inner.code.clone()
    }
    /// The MCP manager, when servers are configured (`/mcp` panel).
    pub fn mcp(&self) -> Option<&Arc<McpManager>> {
        self.inner.mcp.as_ref()
    }
    /// Governed memory, when enabled (`/memory` panel).
    pub fn memory(&self) -> Option<&Arc<MemorySubsystem>> {
        self.inner.memory.as_ref()
    }
    /// The resolved `memory.*` settings (also when memory is disabled).
    pub fn memory_settings(&self) -> &MemorySettings {
        &self.inner.memory_settings
    }
    /// Why built-in memory failed to open when `memory.prehandler.failOpen`
    /// let the runtime start without it.
    pub fn memory_initialization_error(&self) -> Option<&str> {
        self.inner.memory_error.as_deref()
    }
    /// The state the RPC `memory` command reports on and acts against
    /// (archived `ReferenceRpcRuntime` memory fields).
    pub fn memory_rpc_context(&self) -> qt_memory::rpc::RpcMemoryContext {
        qt_memory::rpc::RpcMemoryContext {
            runtime: self.inner.memory.as_ref().map(|m| m.runtime().clone()),
            settings: self.inner.memory_settings.clone(),
            disabled_by_cli: self.inner.options.no_memory,
            initialization_error: self.inner.memory_error.clone().unwrap_or_default(),
            agent_home: self.inner.home.root().to_path_buf(),
        }
    }
    /// Loaded extensions (`/extensions`, commands, UI).
    pub fn extensions(&self) -> &Extensions {
        &self.inner.extensions
    }
    /// Subagent tool and persistent workers.
    pub fn subagents(&self) -> &SubagentSubsystem {
        &self.inner.subagents
    }
    /// Startup diagnostics (extensions, settings, llama, memory, MCP).
    pub fn diagnostics(&self) -> Vec<String> {
        self.inner
            .diagnostics
            .lock()
            .expect("diagnostics lock")
            .clone()
    }
    /// Arguments left over after extension flags were resolved (a value the
    /// CLI attached to a boolean extension flag): further messages.
    pub fn extra_messages(&self) -> &[String] {
        &self.inner.extra_messages
    }

    /// The model chosen by `--provider` / `--model` / `--models`, with the
    /// thinking level from a `:level` suffix or the scope.
    pub fn selected_model(&self) -> Option<(ModelRef, Option<ThinkingLevel>)> {
        self.inner.selected.clone()
    }
    /// The `--models` scope (Ctrl+P cycling in the archived TUI).
    pub fn model_scope(&self) -> &[ScopedModel] {
        &self.inner.scope
    }
    /// The conversation bound by [`Self::attach`].
    pub fn active_conversation(&self) -> Option<Conversation> {
        self.inner.active.lock().expect("active lock").clone()
    }

    /// Present extension `ctx.ui.*` calls with `ui` (headless by default).
    pub fn set_extension_ui(&self, ui: Arc<dyn ExtensionUi>) {
        self.inner.extensions.set_ui(ui);
    }

    pub fn shortcuts(&self) -> Vec<qt_extensions::runtime::ExtensionShortcut> {
        self.inner.extensions.shortcuts()
    }

    pub fn run_shortcut(&self, key: &str) -> Result<Value, String> {
        self.inner.extensions.run_shortcut(key)
    }

    /// Read the attached presenter identity without locking a live conversation.
    pub fn shown_session_id(&self) -> Option<String> {
        use qt_extensions::host::ExtensionHost;
        self.inner.hosts.shown_session()
    }

    pub fn extension_ui(&self) -> Arc<dyn ExtensionUi> {
        self.inner
            .extensions
            .session_ui(self.shown_session_id().as_deref())
    }

    pub fn autocomplete_providers(&self) -> Vec<qt_extensions::ui::AutocompleteProvider> {
        self.inner.extensions.autocomplete_providers()
    }

    /// Receive the event streams of runs that extensions or worker
    /// completions start in interactive conversations (the GUI pumps them
    /// into its transcript). The active conversation is re-bound with it.
    pub fn set_run_sink(&self, sink: Option<RunSink>) {
        *self.inner.run_sink.lock().expect("run sink lock") = sink;
        if let Some(conversation) = self.active_conversation() {
            self.activate(&conversation);
        }
    }

    /// [`Self::set_run_sink`] for front ends with several live
    /// conversations: each run comes with its conversation's session id.
    /// Takes precedence over the plain sink.
    pub fn set_session_run_sink(&self, sink: Option<SessionRunSink>) {
        *self.inner.session_run_sink.lock().expect("run sink lock") = sink;
        if let Some(conversation) = self.active_conversation() {
            self.activate(&conversation);
        }
    }

    /// The run sink for runs started in `conversation`.
    fn sink_for(&self, conversation: &Conversation) -> Option<RunSink> {
        let tagged = self
            .inner
            .session_run_sink
            .lock()
            .expect("run sink lock")
            .clone();
        match tagged {
            Some(sink) => {
                let session = conversation.session_id();
                Some(Arc::new(move |rx| sink(session.clone(), rx)))
            }
            None => self.inner.run_sink.lock().expect("run sink lock").clone(),
        }
    }

    /// Release what a conversation that ended held (see
    /// [`Self::attach`]); nothing for the shown conversation.
    fn release_session(&self, session_id: &str) {
        let shown = self
            .active_conversation()
            .is_some_and(|c| c.session_id() == session_id);
        if shown {
            *self.inner.ended_shown.lock().expect("ended lock") = Some(session_id.to_string());
            return;
        }
        self.inner.hosts.release(session_id);
        self.inner.extensions.ui().release_session(session_id);
        if let Some(memory) = &self.inner.memory {
            memory.release_session(session_id);
        }
        self.inner.subagents.release(&self.inner.engine, session_id);
    }

    /// Hand a run's events to the interactive run sink (the window pumps
    /// them into its transcript, as for runs extensions start). Returns
    /// `false` when no sink is installed.
    pub fn deliver_run(&self, events: async_channel::Receiver<qt_core::AgentEvent>) -> bool {
        let session = qt_core::harness::hooks::hook_session()
            .or_else(|| self.active_conversation().map(|c| c.session_id()));
        let tagged = self
            .inner
            .session_run_sink
            .lock()
            .expect("run sink lock")
            .clone();
        if let (Some(sink), Some(session)) = (tagged, session) {
            sink(session, events);
            return true;
        }
        let sink = self.inner.run_sink.lock().expect("run sink lock").clone();
        match sink {
            Some(sink) => {
                sink(events);
                true
            }
            None => false,
        }
    }

    /// Rows of the `/extensions`, `/skills`, `/prompts` or `/themes`
    /// selector, enabled state from what is loaded now.
    pub fn package_resource_items(
        &self,
        kind: qt_extensions::packages::ResourceKind,
    ) -> Result<Vec<crate::package_resources::PackageResourceItem>, String> {
        use qt_extensions::ExtensionOrigin;
        use qt_extensions::packages::ResourceKind;
        let engine = &self.inner.engine;
        let root = engine.workspace_policy().root().to_path_buf();
        let settings =
            qt_extensions::packages::load_package_settings(&root, self.inner.home.root())?;
        let resources = engine.resources();
        let snapshot = self.inner.extensions.snapshot();
        let loaded: Vec<PathBuf> = match kind {
            ResourceKind::Skills => resources
                .skills
                .skills
                .iter()
                .map(|s| s.path.clone())
                .collect(),
            ResourceKind::Prompts => resources
                .prompt_templates
                .templates
                .iter()
                .map(|t| t.path.clone())
                .collect(),
            ResourceKind::Themes => resources
                .themes
                .themes
                .iter()
                .map(|t| t.path.clone())
                .collect(),
            ResourceKind::Extensions => {
                snapshot.extensions.iter().map(|e| e.path.clone()).collect()
            }
        };
        let external: Vec<(PathBuf, String)> = snapshot
            .extensions
            .iter()
            .filter(|e| !matches!(e.origin, ExtensionOrigin::Package { .. }))
            .map(|e| (e.path.clone(), e.manifest.name.clone()))
            .collect();
        Ok(crate::package_resources::package_resource_items(
            &settings,
            &crate::package_resources::ResourceListing {
                kind,
                loaded: &loaded,
                external_extensions: &external,
            },
        ))
    }

    /// Enable or disable a package resource in its settings file.
    pub fn toggle_package_resource(
        &self,
        item: &crate::package_resources::PackageResourceItem,
        enabled: bool,
    ) -> Result<String, String> {
        crate::package_resources::toggle_package_resource(
            self.inner.engine.workspace_policy().root(),
            self.inner.home.root(),
            item,
            enabled,
        )
    }

    // ----- conversations -----------------------------------------------------

    /// The model a new conversation starts with: the selected model, else
    /// the settings default.
    pub fn startup_model(&self) -> Option<ModelRef> {
        self.inner
            .selected
            .as_ref()
            .map(|(m, _)| m.clone())
            .or_else(|| self.inner.engine.default_model())
    }

    /// Apply `--model` / `--thinking` to a conversation: the selected model
    /// replaces the session's, and the thinking level (flag, then `:level`
    /// suffix) is clamped to the model.
    pub fn apply_startup_selection(&self, conversation: &Conversation) {
        if let Some((model, _)) = &self.inner.selected {
            conversation.select_model(model.clone(), "restore");
        }
        if let Some(level) = self
            .inner
            .options
            .thinking
            .or_else(|| self.inner.selected.as_ref().and_then(|(_, t)| *t))
        {
            conversation.set_thinking(level);
        }
        *self.inner.current_model.lock().expect("model lock") = conversation.model();
    }

    /// Bind `conversation` as the shown one. Every bound conversation keeps
    /// its own extension host, memory capture and subagent workers until it
    /// shuts down; extension calls made from a conversation's hooks, its
    /// runs' memory captures and its workers' completions stay with that
    /// conversation, and the shown one gets calls made outside hooks.
    pub fn attach(&self, conversation: &Conversation, options: AttachOptions) {
        *self.inner.active.lock().expect("active lock") = Some(conversation.clone());
        *self.inner.current_model.lock().expect("model lock") = conversation.model();
        let mut host = ConversationHost::new(conversation.clone());
        if let Some(sink) = options.run_sink.clone() {
            host = host.with_run_sink(sink);
        }
        self.inner.hosts.show(&conversation.session_id(), host);
        self.inner.extensions.set_host(Some(
            self.inner.hosts.clone() as Arc<dyn qt_extensions::host::ExtensionHost>
        ));
        if let Some(memory) = &self.inner.memory {
            memory.attach(self.inner.engine.hooks(), &conversation.session_id());
        }
        let ended = self.inner.ended_shown.lock().expect("ended lock").take();
        let delivery = if options.deliver_subagent_events {
            Some(options.run_sink.unwrap_or_else(|| Arc::new(|_rx| {})))
        } else {
            None
        };
        if !self.inner.engine.is_ssh_project() {
            self.inner
                .subagents
                .bind(&self.inner.engine, conversation, delivery);
        }
        if let Some(ended) = ended.filter(|id| *id != conversation.session_id()) {
            self.release_session(&ended);
        }
    }

    /// Bind `conversation` again (extensions, memory session, subagents)
    /// with the installed run sink, as when it was created. The desktop app
    /// calls this when it brings a thread that kept running in the
    /// background back to the front.
    pub fn activate(&self, conversation: &Conversation) {
        let run_sink = self.sink_for(conversation);
        self.attach(
            conversation,
            AttachOptions {
                run_sink,
                deliver_subagent_events: self.inner.options.mode.is_interactive(),
            },
        );
    }

    /// Start the interactive background services: the Dreaming worker, the
    /// periodic model refresh and MCP connections (idempotent).
    pub fn start_background_services(&self) {
        if self.inner.background.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.engine.start_ssh_worker();
        if let Some(memory) = &self.inner.memory {
            memory.start_background();
        }
        if !self.inner.engine.is_offline() {
            *self.inner.refresh.lock().expect("refresh lock") =
                Some(self.inner.engine.start_model_refresh());
        }
        if self.inner.mcp.is_some() {
            let runtime = self.clone();
            let task = self
                .inner
                .engine
                .spawn(async move { runtime.connect_mcp_async().await });
            *self.inner.mcp_start.lock().expect("MCP startup lock") = Some(task);
        }
    }

    /// Listings of the periodic model refresh (interactive).
    pub fn model_refresh(&self) -> Option<async_channel::Receiver<qt_core::engine::ModelListing>> {
        self.inner
            .refresh
            .lock()
            .expect("refresh lock")
            .as_ref()
            .map(|r| r.listings.clone())
    }

    async fn connect_mcp_async(&self) {
        let Some(manager) = self.inner.mcp.clone() else {
            return;
        };
        if self.inner.mcp_connected.swap(true, Ordering::SeqCst) {
            return;
        }
        let notes = manager.connect_all().await;
        self.inner
            .diagnostics
            .lock()
            .expect("diagnostics lock")
            .extend(notes);
    }

    /// Connect every MCP server and wait (print / JSON modes).
    pub fn connect_mcp(&self) {
        let runtime = self.clone();
        self.inner
            .engine
            .block_on(async move { runtime.connect_mcp_async().await });
    }

    /// Run an extension slash command (`SlashAction::Extension`). Commands
    /// may open dialogs, so GUI front ends call this off the UI thread.
    pub fn run_extension_command(&self, name: &str, arguments: &str) -> Result<Vec<String>> {
        self.inner
            .extensions
            .run_command(name, arguments)
            .map(|o| o.lines)
            .map_err(|e| anyhow!(e))
    }

    /// Reload extensions and resources (`/reload`).
    pub fn reload(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let result = self.inner.extensions.reload();
        lines.extend(result.diagnostics.iter().cloned());
        self.inner
            .engine
            .set_extension_commands(extension_slash_commands(&self.inner.extensions));
        self.inner
            .engine
            .set_extensions_info(extension_infos(&self.inner.extensions));
        lines.extend(self.inner.engine.reload_resources());
        lines
    }

    /// Stop the active conversation and every subsystem, waiting at most
    /// `capture_timeout` for memory capture to finish.
    pub fn shutdown(&self, capture_timeout: Duration) {
        if let Some(conversation) = self.active_conversation() {
            conversation.shutdown();
        }
        let refresh = self.inner.refresh.lock().expect("refresh lock").take();
        let mcp_start = self
            .inner
            .mcp_start
            .lock()
            .expect("MCP startup lock")
            .take();
        let runtime = self.clone();
        self.inner.engine.block_on(async move {
            if let Some(refresh) = refresh {
                refresh.stop_and_wait().await;
            }
            if let Some(task) = mcp_start {
                task.abort();
                let _ = task.await;
            }
            runtime.inner.subagents.shutdown().await;
            if let Some(mcp) = &runtime.inner.mcp {
                mcp.shutdown().await;
            }
            runtime.inner.local_models.shutdown().await;
        });
        if let Some(memory) = &self.inner.memory {
            memory.shutdown(capture_timeout);
        }
        self.inner.extensions.uninstall_hooks();
        self.inner.extensions.set_host(None);
        self.inner.engine.set_memory_context(None);
        self.inner.index.stop_all();
    }

    /// Tools that would be offered to a new conversation, by name.
    pub fn tool_names(&self) -> Vec<String> {
        self.inner
            .engine
            .tools()
            .iter()
            .map(|t: &Arc<dyn Tool>| t.name().to_string())
            .collect()
    }
}
