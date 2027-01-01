//! Shared desktop service controls and the egui extension-dialog presenter.
//!
//! The shell owns placement of this panel.  `Services` deliberately only
//! reads cheap runtime snapshots while drawing; operations that can do I/O are
//! represented by the existing conversation/composer command paths.

mod extension_keys;
mod extension_ui;
mod llama;
mod memory;
mod ollama;
mod panels;
mod subagents;

use std::sync::Arc;

use egui::{Color32, RichText, Ui};
use qt_core::Conversation;
use qt_runtime::Runtime;
use qt_runtime::qt_extensions::ui::NotifyKind;

use extension_ui::EguiExtensionUi;

/// The compact service inspector shared by a project's egui views.
pub struct Services {
    panels: panels::Panels,
    runtime: Runtime,
    extension_ui: Arc<EguiExtensionUi>,
    show_details: bool,
    action_tx: async_channel::Sender<ActionResult>,
    action_rx: async_channel::Receiver<ActionResult>,
    action_busy: Option<String>,
    action_output: Vec<String>,
}

struct ActionResult {
    title: String,
    lines: Vec<String>,
}

impl Services {
    /// Consume an explicit Memory navigation request from this project's panel.
    pub(crate) fn take_memory_session(&mut self) -> Option<String> {
        self.panels.memory.take_session()
    }

    /// Installs the egui presenter before extension commands can run.
    pub fn new(runtime: Runtime, ui_thread: std::thread::ThreadId) -> Self {
        let extension_ui = Arc::new(EguiExtensionUi::new(ui_thread));
        runtime.set_extension_ui(extension_ui.clone());
        let (action_tx, action_rx) = async_channel::unbounded();
        Self {
            panels: Default::default(),
            runtime,
            extension_ui,
            show_details: false,
            action_tx,
            action_rx,
            action_busy: None,
            action_output: Vec::new(),
        }
    }

    /// Draw cheap snapshots plus a small set of command-backed actions.
    pub fn ui(&mut self, ui: &mut Ui, conversation: &Conversation) {
        self.poll_actions();
        if ui
            .add_enabled(
                self.action_busy.is_none(),
                egui::Button::new(crate::launcher::LABEL),
            )
            .clicked()
        {
            self.action_busy = Some("Installing launcher".into());
            let tx = self.action_tx.clone();
            std::thread::spawn(move || {
                let result = crate::launcher::install().unwrap_or_else(|e| format!("{e:#}"));
                let _ = tx.try_send(ActionResult {
                    title: "Launcher".into(),
                    lines: vec![result],
                });
            });
        }
        ui.horizontal(|ui| {
            ui.heading("Services");
            if ui
                .button(if self.show_details {
                    "Hide details"
                } else {
                    "Details"
                })
                .clicked()
            {
                self.show_details = !self.show_details;
            }
        });
        ui.label(format!("Thread: {}", conversation.session_id()));

        let index = self.runtime.index_service().status();
        let index_text = if index.scan_active {
            format!("Index: scanning {}%", index.scan_progress_percent)
        } else if index.generation == 0 {
            "Index: not scanned".into()
        } else {
            format!(
                "Index: {} files (generation {})",
                index.files, index.generation
            )
        };
        status(ui, &index_text, !index.last_error.is_empty());

        let mcp = self
            .runtime
            .mcp()
            .map(|manager| manager.snapshots())
            .unwrap_or_default();
        let failed_mcp = mcp.iter().any(|server| {
            matches!(
                &server.status,
                qt_runtime::qt_mcp::ServerStatus::Failed(_)
                    | qt_runtime::qt_mcp::ServerStatus::Unsupported(_)
            )
        });
        status(
            ui,
            &format!("MCP: {} server{}", mcp.len(), plural(mcp.len())),
            failed_mcp,
        );

        let workers = self.runtime.subagents().workers(&conversation.session_id());
        let active_workers = workers.iter().filter(|worker| worker.active).count();
        status(
            ui,
            &format!(
                "Subagents: {} worker{} ({} active)",
                workers.len(),
                plural(workers.len()),
                active_workers
            ),
            false,
        );

        let extensions = self.runtime.extensions().snapshot();
        status(
            ui,
            &format!("Extensions: {} loaded", extensions.extensions.len()),
            !extensions.diagnostics.is_empty(),
        );

        let memory = if self.runtime.memory().is_some() {
            "Memory: enabled"
        } else {
            "Memory: disabled"
        };
        status(
            ui,
            memory,
            self.runtime.memory_initialization_error().is_some(),
        );

        let local = self.runtime.local_models().status();
        let active_local = local.iter().filter(|worker| worker.active).count();
        status(
            ui,
            &format!(
                "Local models: {} worker{} ({} active)",
                local.len(),
                plural(local.len()),
                active_local
            ),
            false,
        );

        if self.show_details {
            ui.separator();
            ui.label(format!(
                "llama models: {}",
                self.runtime
                    .llama()
                    .model_infos(&self.runtime.engine().settings())
                    .len()
            ));
            if !index.last_error.is_empty() {
                status(ui, &format!("Index error: {}", index.last_error), true);
            }
            for diagnostic in self.runtime.diagnostics() {
                status(ui, &diagnostic, true);
            }
            for diagnostic in &extensions.diagnostics {
                status(ui, diagnostic, true);
            }
            for worker in local {
                ui.small(format!(
                    "local/{} · {}{}",
                    worker.id,
                    worker.kind,
                    if worker.active { " · active" } else { "" }
                ));
            }
        }

        ui.separator();
        ui.label(RichText::new("Service actions").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Rescan index").clicked() {
                self.run_action(conversation, "index", "rescan", "Index rescan");
            }
            if ui.button("MCP status").clicked() {
                self.run_action(conversation, "mcp", "status", "MCP status");
            }
            if ui.button("Reconnect MCP").clicked() {
                self.run_action(conversation, "mcp", "reconnect", "MCP reconnect");
            }
            if ui.button("Memory status").clicked() {
                self.run_action(conversation, "memory", "status", "Memory status");
            }
            if ui.button("Run memory dream").clicked() {
                self.run_action(conversation, "memory", "dream run", "Memory dream");
            }
        });
        if let Some(busy) = &self.action_busy {
            ui.spinner();
            ui.label(format!("{busy}…"));
        }
        if !self.action_output.is_empty() {
            ui.label(RichText::new("Latest action output").strong());
            egui::ScrollArea::vertical()
                .max_height(140.0)
                .show(ui, |ui| {
                    for line in &self.action_output {
                        ui.monospace(line);
                    }
                });
        }
    }

    /// Draw and answer extension prompts. Call this once per egui frame at
    /// the application overlay level, rather than inside a selected thread.
    pub fn overlays(&mut self, ctx: &egui::Context) {
        self.extension_ui.overlays(ctx);
        if let Some(c) = self.runtime.shown_session_id() {
            self.extension_ui.session(&c).overlays(ctx);
        }
    }

    pub fn extension_status(&self, ui: &mut Ui) {
        if let Some(c) = self.runtime.shown_session_id() {
            self.extension_ui.session(&c).chrome(ui);
        } else {
            self.extension_ui.chrome(ui);
        }
    }

    pub fn extension_shortcuts(&self, ctx: &egui::Context) {
        for shortcut in self.runtime.shortcuts() {
            if let Some((modifiers, key)) = extension_keys::parse(&shortcut.key)
                && ctx.input_mut(|input| input.consume_key(modifiers, key))
            {
                let runtime = self.runtime.clone();
                let presenter = self.runtime.extension_ui();
                std::thread::spawn(move || {
                    if let Err(error) = runtime.run_shortcut(&shortcut.key) {
                        presenter.notify(&error, NotifyKind::Error);
                    }
                });
            }
        }
    }

    /// True while an extension dialog owns keyboard input.
    pub fn needs_input(&self) -> bool {
        self.extension_ui.needs_input()
            || self
                .runtime
                .shown_session_id()
                .is_some_and(|c| self.extension_ui.pending(&c))
    }

    pub fn needs_input_for(&self, id: &str) -> bool {
        self.extension_ui.pending(id)
            || (self.extension_ui.needs_input()
                && self.runtime.shown_session_id().is_some_and(|c| c == id))
    }

    fn poll_actions(&mut self) {
        while let Ok(result) = self.action_rx.try_recv() {
            self.action_busy = None;
            self.action_output = std::iter::once(result.title).chain(result.lines).collect();
        }
    }

    fn run_action(
        &mut self,
        conversation: &Conversation,
        command: &'static str,
        arguments: &'static str,
        title: &'static str,
    ) {
        if self.action_busy.is_some() {
            return;
        }
        self.action_busy = Some(title.into());
        self.action_output.clear();
        let runtime = self.runtime.clone();
        let conversation = conversation.clone();
        let tx = self.action_tx.clone();
        let engine = runtime.engine().clone();
        engine.spawn(async move {
            let response = runtime
                .run_subsystem_command(&conversation, command, arguments)
                .await;
            let _ = tx
                .send(ActionResult {
                    title: title.into(),
                    lines: response.lines,
                })
                .await;
        });
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn status(ui: &mut Ui, text: &str, problem: bool) {
    let color = if problem {
        Color32::from_rgb(210, 90, 75)
    } else {
        ui.visuals().text_color()
    };
    ui.label(RichText::new(text).color(color));
}
