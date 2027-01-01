use super::*;
use crate::layouts::Pane;
use qt_runtime::index_commands::*;
use qt_runtime::mcp_commands::{read_lines, resource_rows, status_text};
use serde_json::Value;
use std::collections::HashMap;
/// Query modes of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryMode {
    Symbol,
    Analyze,
    References,
    Search,
    BuildContext,
    Tree,
    Call,
}

impl QueryMode {
    pub const ALL: [QueryMode; 7] = [
        Self::Symbol,
        Self::Analyze,
        Self::References,
        Self::Search,
        Self::BuildContext,
        Self::Tree,
        Self::Call,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Symbol => "Symbol",
            Self::Analyze => "Analyze file",
            Self::References => "References",
            Self::Search => "Search",
            Self::BuildContext => "Build context",
            Self::Tree => "Operations",
            Self::Call => "Call",
        }
    }

    /// Placeholders of the primary and secondary fields.
    pub fn placeholders(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Symbol => (
                "Identifier, e.g. ToolRegistry::prepare or Store.save",
                Some("File filter (optional)"),
            ),
            Self::Analyze | Self::BuildContext => {
                ("Project-relative file, e.g. src/main.cpp", None)
            }
            Self::References => ("Function or method name", None),
            Self::Search => ("Search terms", None),
            Self::Tree => ("Category (core, code, fs, git, build) or empty", None),
            Self::Call => (
                "Operation, e.g. fs.read",
                Some("JSON arguments, e.g. {\"file\":\"README.md\"}"),
            ),
        }
    }

    /// `(tool, arguments, label)` for the fields, or the problem.
    pub fn request(
        self,
        primary: &str,
        secondary: &str,
        flag: bool,
        direction: &str,
    ) -> Result<(&'static str, Value, String), String> {
        let primary_trimmed = primary.trim();
        let missing = || format!("{} needs a value.", self.label());
        match self {
            Self::Symbol => symbol_arguments(primary, secondary, "", flag)
                .map(|a| ("symbol", a, format!("symbol {primary_trimmed}")))
                .ok_or_else(missing),
            Self::Analyze => file_arguments(primary)
                .map(|a| ("analyze_file", a, format!("analyze_file {primary_trimmed}")))
                .ok_or_else(missing),
            Self::BuildContext => file_arguments(primary)
                .map(|a| {
                    (
                        "build_context",
                        a,
                        format!("build_context {primary_trimmed}"),
                    )
                })
                .ok_or_else(missing),
            Self::References => references_arguments(primary, direction, None)
                .map(|a| {
                    (
                        "references",
                        a,
                        format!("references {primary_trimmed} ({direction})"),
                    )
                })
                .ok_or_else(missing),
            Self::Search => search_arguments(primary, flag)
                .map(|a| ("search_index", a, format!("search_index {primary_trimmed}")))
                .ok_or_else(missing),
            Self::Tree => {
                let category = primary_trimmed.to_ascii_lowercase();
                if !category.is_empty() && !INDEX_CATEGORIES.iter().any(|(c, _)| *c == category) {
                    return Err(format!("unknown index category: {category}"));
                }
                let label = if category.is_empty() {
                    "index tree".to_string()
                } else {
                    format!("index tree: {category}")
                };
                Ok(("index", tree_request(Some(&category), flag), label))
            }
            Self::Call => {
                if primary_trimmed.is_empty() {
                    return Err(missing());
                }
                let args = parse_json_object(secondary)
                    .ok_or_else(|| "index arguments must be a JSON object.".to_string())?;
                Ok((
                    "index",
                    call_request(primary_trimmed, args),
                    format!("index call: {primary_trimmed}"),
                ))
            }
        }
    }

    /// Label of the checkbox, when the mode has one.
    pub fn flag_label(self) -> Option<&'static str> {
        match self {
            Self::Symbol => Some("Include source context"),
            Self::Search => Some("FTS5 syntax"),
            Self::Tree => Some("Include schemas"),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Panels {
    forms: HashMap<Pane, Form>,
    pub(super) memory: memory::Memory,
    subagents: subagents::Subagents,
    ollama: ollama::Ollama,
    show_ollama: bool,
}
type Resources = Vec<(String, String, String, String)>;
#[derive(Default)]
struct Form {
    llama: super::llama::LlamaUi,
    input: String,
    other: String,
    flag: bool,
    direction: usize,
    mode: Option<QueryMode>,
    output: Vec<String>,
    resources: Resources,
    result: Option<async_channel::Receiver<(Vec<String>, Resources)>>,
    page: Option<ResourcePage>,
    request: Option<ResourceRequest>,
}

#[derive(Clone)]
enum ResourceAction {
    Browse(Option<String>),
    Read(String),
}

struct ResourceRequest {
    action: ResourceAction,
    result: async_channel::Receiver<Result<Value, String>>,
    _cancel: tokio_util::sync::DropGuard,
}

struct ResourcePage {
    server: String,
    next: Option<String>,
    seen: std::collections::HashSet<String>,
    pages: usize,
    stopped: Option<String>,
}
impl Services {
    pub(crate) fn command(&mut self, pane: Pane, cmd: &str) {
        let (name, args) = cmd.split_once(' ').unwrap_or((cmd, ""));
        if pane == Pane::Memory {
            self.panels.memory.command(&self.runtime, args);
        }
        if pane == Pane::Models {
            self.panels.show_ollama = name == "ollama";
            if self.panels.show_ollama {
                self.panels.ollama.command(args);
            }
        }
    }
    pub(crate) fn panel(&mut self, ui: &mut Ui, c: &Conversation, pane: Pane) {
        let runtime = &self.runtime;
        ui.heading(pane.title());
        ui.separator();
        if pane == Pane::Memory {
            return self.panels.memory.ui(ui, runtime);
        }
        if pane == Pane::Workers {
            return self.panels.subagents.ui(ui, runtime, c);
        }
        if pane == Pane::Models {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.panels.show_ollama, false, "llama.cpp");
                ui.selectable_value(&mut self.panels.show_ollama, true, "Ollama");
            });
            if self.panels.show_ollama {
                return self.panels.ollama.ui(ui, runtime);
            }
        }
        let form = self.panels.forms.entry(pane.clone()).or_default();
        if let Some(rx) = &form.result {
            match rx.try_recv() {
                Ok((lines, resources)) => {
                    form.output = lines;
                    form.resources = resources;
                    form.result = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    form.output = vec!["Operation stopped".into()];
                    form.result = None;
                }
                Err(_) => {
                    ui.spinner();
                }
            }
        }
        ui.add_enabled_ui(form.result.is_none(), |ui| match pane {
            Pane::Index => form.index(ui, runtime, c),
            Pane::Mcp => form.mcp(ui, runtime, c),
            Pane::Models => form.llama(ui, runtime, c),
            _ => {}
        });
        ui.separator();
        if !form.output.is_empty() {
            if ui.small_button("Copy result").clicked() {
                ui.ctx().copy_text(form.output.join("\n"));
            }
            for line in &form.output {
                ui.monospace(line);
            }
        }
    }
}
impl Form {
    fn start(
        &mut self,
        r: &Runtime,
        f: impl std::future::Future<Output = (Vec<String>, Resources)> + Send + 'static,
    ) {
        if self.result.is_some() {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.result = Some(rx);
        r.engine().spawn(async move {
            let _ = tx.send(f.await).await;
        });
    }
    fn run(&mut self, r: &Runtime, c: &Conversation, name: &'static str, args: impl Into<String>) {
        if name == "mcp" {
            self.request = None;
            self.page = None;
            self.resources.clear();
        }
        let args = args.into();
        let (rt, conv) = (r.clone(), c.clone());
        self.start(r, async move {
            (
                rt.run_subsystem_command(&conv, name, &args).await.lines,
                vec![],
            )
        });
    }
    fn buttons(
        &mut self,
        ui: &mut Ui,
        r: &Runtime,
        c: &Conversation,
        name: &'static str,
        commands: &[&str],
    ) {
        ui.horizontal_wrapped(|ui| {
            for cmd in commands {
                if ui.button(*cmd).clicked() {
                    self.run(r, c, name, *cmd);
                }
            }
        });
    }
    fn index(&mut self, ui: &mut Ui, r: &Runtime, c: &Conversation) {
        let status = r.index_service().status();
        ui.label(format!(
            "{} files · generation {}",
            status.files, status.generation
        ));
        ui.monospace(r.index_service().project_root().display().to_string());
        ui.label(format!(
            "Service {} · full-text search {} · {} compile commands",
            if status.running { "running" } else { "stopped" },
            if status.sqlite_fts_available {
                "available"
            } else {
                "unavailable"
            },
            status.compile_commands
        ));
        if status.index_stale {
            ui.weak("Snapshot is stale; rescan pending.");
        }
        if !status.build_metadata_summary.is_empty() {
            ui.label(&status.build_metadata_summary);
        }
        ui.collapsing("Index database", |ui| {
            ui.monospace(status.sqlite_database.display().to_string());
        });
        if status.scan_active {
            ui.add(
                egui::ProgressBar::new(status.scan_progress_percent as f32 / 100.)
                    .show_percentage(),
            );
        }
        if !status.last_error.is_empty() {
            ui.label(status.last_error);
        }
        self.buttons(
            ui,
            r,
            c,
            "index",
            &["status", "summary", "metadata", "rescan"],
        );
        ui.separator();
        let mode = self.mode.get_or_insert(QueryMode::Search);
        ui.horizontal_wrapped(|ui| {
            for item in QueryMode::ALL {
                if ui.selectable_value(mode, item, item.label()).changed() {
                    self.other.clear();
                    self.flag = false;
                }
            }
        });
        let (a, b) = mode.placeholders();
        ui.add(egui::TextEdit::singleline(&mut self.input).hint_text(a));
        if let Some(b) = b {
            ui.add(egui::TextEdit::singleline(&mut self.other).hint_text(b));
        }
        if let Some(label) = mode.flag_label() {
            ui.checkbox(&mut self.flag, label);
        }
        let dirs = ["both", "inbound", "outbound"];
        if *mode == QueryMode::References {
            ui.horizontal_wrapped(|ui| {
                for (i, d) in dirs.iter().enumerate() {
                    ui.selectable_value(&mut self.direction, i, *d);
                }
            });
        }
        if ui.button("Run query").clicked() {
            match mode.request(&self.input, &self.other, self.flag, dirs[self.direction]) {
                Err(e) => self.output = vec![e],
                Ok((tool, args, label)) => {
                    let rt = r.clone();
                    self.start(r, async move {
                        let out = rt.run_index_tool(tool, args).await;
                        (index_result_lines(&label, &out), vec![])
                    });
                }
            }
        }
    }
    fn mcp(&mut self, ui: &mut Ui, r: &Runtime, c: &Conversation) {
        if let Some(request) = &self.request {
            match request.result.try_recv() {
                Ok(result) => {
                    let action = &request.action;
                    match (action, result) {
                        (ResourceAction::Read(uri), Ok(value)) => {
                            self.output = read_lines(uri, &value)
                        }
                        (_, Err(error)) => self.output = vec![error],
                        (ResourceAction::Browse(cursor), Ok(value)) => {
                            if let Some(page) = &mut self.page {
                                // Only successful pages consume their continuation.
                                if let Some(cursor) = cursor {
                                    page.seen.insert(cursor.clone());
                                }
                                for row in resource_rows(&value) {
                                    if !self.resources.contains(&row) {
                                        self.resources.push(row);
                                    }
                                }
                                page.pages += 1;
                                let cursor = value
                                    .get("nextCursor")
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.is_empty());
                                page.stopped = match cursor {
                                    Some(s) if page.seen.contains(s) => {
                                        Some("Stopped because the server repeated a cursor.".into())
                                    }
                                    Some(_) if page.pages >= 100 => Some(
                                        "Stopped at the 100-page limit. More resources may exist."
                                            .into(),
                                    ),
                                    _ => None,
                                };
                                page.next = value
                                    .get("nextCursor")
                                    .and_then(Value::as_str)
                                    .filter(|s| {
                                        !s.is_empty() && !page.seen.contains(*s) && page.pages < 100
                                    })
                                    .map(str::to_owned);
                                self.output = vec![format!(
                                    "{} resources · {} pages",
                                    self.resources.len(),
                                    page.pages
                                )];
                            }
                        }
                    }
                    self.request = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.request = None;
                    self.output = vec!["Resource request stopped".into()];
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if ui.button("Cancel request").clicked() {
                            self.request = None;
                            self.output = vec!["Resource request cancelled.".into()];
                        }
                    });
                }
            }
        }
        self.buttons(ui, r, c, "mcp", &["setup", "tools", "status", "reconnect"]);
        let Some(manager) = r.mcp() else {
            ui.weak("MCP is not configured.");
            return;
        };
        let servers = manager.snapshots();
        if servers.is_empty() {
            ui.weak("No MCP servers configured. Use Setup for configuration paths.");
        }
        for server in servers {
            ui.push_id(server.name.clone(), |ui| {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&server.name);
                        if server.enabled && server.sampling_enabled {
                            ui.label("Model requests on").on_hover_text(
                                "This server can send prompts to your model and receive replies. Provider charges may apply. Chat and files are not automatically included. Set sampling.enabled to false and restart QT to turn this off.",
                            );
                        } else {
                            ui.label("Model requests off").on_hover_text(
                                "This server cannot request model replies while the server or sampling is disabled.",
                            );
                        }
                    });
                    ui.label(format!(
                        "{} · {} · {} tools",
                        server.transport,
                        status_text(&server.status),
                        server.tools.len()
                    ));
                    ui.monospace(&server.target);
                    if let Some(info) = &server.info {
                        ui.weak(format!(
                            "Protocol {} · resources {}",
                            info.protocol_version,
                            if info.supports_resources() {
                                "supported"
                            } else {
                                "not offered"
                            }
                        ));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(server.enabled, egui::Button::new("Reconnect"))
                            .clicked()
                        {
                            self.run(r, c, "mcp", format!("reconnect {}", server.name));
                        }
                        if ui
                            .add_enabled(
                                server.status == qt_runtime::qt_mcp::ServerStatus::Connected,
                                egui::Button::new("Browse resources"),
                            )
                            .clicked()
                        {
                            self.resources.clear();
                            self.page = Some(ResourcePage {
                                server: server.name.clone(),
                                next: None,
                                seen: Default::default(),
                                pages: 0,
                                stopped: None,
                            });
                            self.resource_request(
                                r,
                                manager.clone(),
                                server.name.clone(),
                                ResourceAction::Browse(None),
                            );
                        }
                    });
                    ui.collapsing("Server tools", |ui| {
                        if server.tools.is_empty() {
                            ui.weak("No tools discovered.");
                        }
                        for tool in &server.tools {
                            ui.monospace(&tool.registered_name);
                            ui.label(&tool.description);
                        }
                    });
                })
            });
        }
        if let Some(page) = &self.page {
            ui.label(format!("{} · page {}", page.server, page.pages));
            if let Some(reason) = &page.stopped {
                ui.weak(reason);
            }
            if let Some(cursor) = page.next.clone() {
                let server = page.server.clone();
                if ui
                    .add_enabled(
                        self.request.is_none(),
                        egui::Button::new("Next resources page"),
                    )
                    .clicked()
                {
                    self.resource_request(
                        r,
                        manager.clone(),
                        server,
                        ResourceAction::Browse(Some(cursor)),
                    );
                }
            }
        }
        for (server, uri, name, mime) in self.resources.clone() {
            let clicked = ui
                .push_id((&server, &uri), |ui| {
                    ui.link(format!("{server} · {name}  {mime}"))
                        .on_hover_text(&uri)
                        .clicked()
                })
                .inner;
            if clicked {
                self.resource_request(r, manager.clone(), server, ResourceAction::Read(uri));
            }
        }
    }
    fn resource_request(
        &mut self,
        r: &Runtime,
        manager: std::sync::Arc<qt_runtime::qt_mcp::McpManager>,
        server: String,
        action: ResourceAction,
    ) {
        let (tx, result) = async_channel::bounded(1);
        let cancel = tokio_util::sync::CancellationToken::new();
        // Dropping a request cancels the transport and disconnects its reply
        // from the current list, even if the server ignores cancellation.
        self.request = Some(ResourceRequest {
            action: action.clone(),
            result,
            _cancel: cancel.clone().drop_guard(),
        });
        self.output.clear();
        r.engine().spawn(async move {
            let response = match action {
                ResourceAction::Browse(cursor) => {
                    manager
                        .resource_page(&server, cursor.as_deref(), Some(&cancel))
                        .await
                }
                ResourceAction::Read(uri) => {
                    manager.read_resource(&server, &uri, Some(&cancel)).await
                }
            };
            let _ = tx.send(response.map_err(|e| e.to_string())).await;
        });
    }
    fn llama(&mut self, ui: &mut Ui, r: &Runtime, c: &Conversation) {
        if let Some(action) = self.llama.ui(ui, r) {
            match action {
                super::llama::Action::Command(line) => self.run(r, c, "llama", line),
                super::llama::Action::UseModel(id) => {
                    let (rt, conv) = (r.clone(), c.clone());
                    self.start(r, async move {
                        let model = qt_core::ModelRef::new("llama", id);
                        let result = (|| -> anyhow::Result<()> {
                            anyhow::ensure!(
                                rt.engine().provider("llama").is_some_and(|p| p.is_ready()),
                                "llama provider is unavailable"
                            );
                            rt.engine().set_default_model(&model)?;
                            conv.set_model(model.clone());
                            Ok(())
                        })();
                        (
                            vec![match result {
                                Ok(()) => format!("Chat model set to {model}."),
                                Err(e) => format!("Could not select model: {e:#}"),
                            }],
                            vec![],
                        )
                    });
                }
            }
        }
    }
}
