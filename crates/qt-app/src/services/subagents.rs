//! Review and run scoped subagent requests through the conversation's tool.
use super::*;
use qt_core::tools::{MutationPolicy, Tool};
use qt_runtime::qt_subagents::commands::definition_lines;
use qt_runtime::qt_subagents::definitions::{
    SubagentDefinition, SubagentSource, discover_subagents,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
struct Step {
    role: String,
    task: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Single,
    Parallel,
    Chain,
}

#[derive(Default)]
pub(super) struct Subagents {
    scope: usize,
    loaded_scope: Option<usize>,
    loading: Option<async_channel::Receiver<Vec<SubagentDefinition>>>,
    roles: Vec<SubagentDefinition>,
    selected: String,
    mode: Mode,
    steps: Vec<Step>,
    trusted: bool,
    review: Option<Value>,
    running: Option<(CancellationToken, async_channel::Receiver<String>)>,
    output: String,
}

impl Drop for Subagents {
    fn drop(&mut self) {
        if let Some((cancel, _)) = &self.running {
            cancel.cancel();
        }
    }
}

impl Subagents {
    pub(super) fn ui(&mut self, ui: &mut Ui, r: &Runtime, c: &Conversation) {
        use qt_runtime::qt_subagents::commands::tool_result_lines;
        let scopes = ["user", "project", "both"];
        ui.horizontal_wrapped(|ui| {
            for (i, scope) in scopes.iter().enumerate() {
                if ui.selectable_value(&mut self.scope, i, *scope).changed() {
                    self.loaded_scope = None;
                    self.loading = None;
                    self.selected.clear();
                    self.steps.clear();
                    self.trusted = false;
                    self.review = None;
                }
            }
            if ui.button("Refresh roles").clicked() {
                self.loaded_scope = None;
                self.loading = None;
                self.trusted = false;
                self.review = None;
            }
        });
        if self.loaded_scope != Some(self.scope) && self.loading.is_none() {
            let (tx, rx) = async_channel::bounded(1);
            self.loading = Some(rx);
            let home = r.agent_home().root().to_path_buf();
            let cwd = c.engine().cwd().to_path_buf();
            let scope = scopes[self.scope];
            r.engine().spawn(async move {
                let roles = tokio::task::spawn_blocking(move || {
                    discover_subagents(&home, &cwd, scope).agents
                })
                .await
                .unwrap_or_default();
                let _ = tx.send(roles).await;
            });
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(roles) => {
                    self.roles = roles;
                    self.loaded_scope = Some(self.scope);
                    self.loading = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.loading = None;
                    self.output = "Role discovery stopped.".into();
                }
                Err(_) => {
                    ui.spinner();
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
        if let Some((cancel, rx)) = &self.running {
            match rx.try_recv() {
                Ok(output) => {
                    self.output = output;
                    self.running = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.output = "Subagent run stopped.".into();
                    self.running = None;
                }
                Err(_) => {
                    ui.spinner();
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                    if ui.button("Cancel run").clicked() {
                        cancel.cancel();
                    }
                }
            }
        }
        ui.add_enabled_ui(
            self.running.is_none() && self.loaded_scope == Some(self.scope),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (mode, label) in [
                        (Mode::Single, "One task"),
                        (Mode::Parallel, "Parallel"),
                        (Mode::Chain, "Chain"),
                    ] {
                        if ui.selectable_value(&mut self.mode, mode, label).changed() {
                            self.review = None;
                            self.trusted = false;
                        }
                    }
                });
                egui::ComboBox::from_id_salt("subagent-inspect")
                    .selected_text(if self.selected.is_empty() {
                        "Inspect a role"
                    } else {
                        &self.selected
                    })
                    .show_ui(ui, |ui| {
                        for role in &self.roles {
                            if ui
                                .selectable_value(
                                    &mut self.selected,
                                    role.name.clone(),
                                    format!("{} [{}]", role.name, role.source),
                                )
                                .changed()
                            {
                                if self.mode == Mode::Single
                                    && let Some(step) = self.steps.first_mut()
                                {
                                    step.role = role.name.clone();
                                }
                                self.trusted = false;
                                self.review = None;
                            }
                        }
                    });
                if let Some(role) = self.roles.iter().find(|r| r.name == self.selected) {
                    for line in definition_lines(role) {
                        ui.weak(line);
                    }
                    ui.collapsing("Definition instructions", |ui| {
                        ui.label(&role.system_prompt);
                    });
                }
                ui.separator();
                if self.steps.is_empty() {
                    self.steps.push(Step {
                        role: self.selected.clone(),
                        ..Default::default()
                    });
                }
                if self.mode == Mode::Single {
                    self.steps.truncate(1);
                }
                let mut remove = None;
                for (index, step) in self.steps.iter_mut().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("role")
                                .selected_text(if step.role.is_empty() {
                                    "Choose role"
                                } else {
                                    &step.role
                                })
                                .show_ui(ui, |ui| {
                                    for role in &self.roles {
                                        if ui
                                            .selectable_value(
                                                &mut step.role,
                                                role.name.clone(),
                                                &role.name,
                                            )
                                            .changed()
                                        {
                                            self.trusted = false;
                                            self.review = None;
                                        }
                                    }
                                });
                            if ui.small_button("Inspect").clicked() {
                                self.selected = step.role.clone();
                            }
                            if self.mode != Mode::Single && ui.small_button("Remove").clicked() {
                                remove = Some(index);
                            }
                        });
                        if ui
                            .add(
                                egui::TextEdit::multiline(&mut step.task)
                                    .hint_text(if self.mode == Mode::Chain {
                                        "Task (use {previous} for prior output)"
                                    } else {
                                        "Task"
                                    })
                                    .desired_rows(2),
                            )
                            .changed()
                        {
                            self.review = None;
                        }
                    });
                }
                if let Some(i) = remove {
                    self.steps.remove(i);
                    self.review = None;
                    self.trusted = false;
                }
                if self.mode != Mode::Single && ui.button("Add task").clicked() {
                    self.steps.push(Step {
                        role: self.selected.clone(),
                        ..Default::default()
                    });
                    self.review = None;
                    self.trusted = false;
                }
                let needs_trust = self.steps.iter().any(|step| {
                    self.roles.iter().any(|role| {
                        role.name == step.role
                            && role.source == SubagentSource::Project
                            && role.file_path.is_some()
                    })
                });
                if needs_trust {
                    ui.checkbox(
                        &mut self.trusted,
                        "I reviewed and trust the selected repository role definitions",
                    );
                }
                let valid = !self.steps.is_empty()
                    && self.steps.iter().all(|s| {
                        !s.task.trim().is_empty() && self.roles.iter().any(|r| r.name == s.role)
                    });
                let mut focus_review = false;
                if ui
                    .add_enabled(
                        valid && (!needs_trust || self.trusted),
                        egui::Button::new("Review request"),
                    )
                    .clicked()
                {
                    let tasks: Vec<_> = self
                        .steps
                        .iter()
                        .map(|s| json!({"agent": s.role, "task": s.task.trim()}))
                        .collect();
                    let mut args = match self.mode {
                        Mode::Single => tasks[0].clone(),
                        Mode::Parallel => json!({"tasks": tasks}),
                        Mode::Chain => json!({"chain": tasks}),
                    };
                    args["agentScope"] = json!(scopes[self.scope]);
                    // The checkbox applies to the exact request shown below.
                    if needs_trust {
                        args["confirmProjectAgents"] = json!(false);
                    }
                    self.review = Some(args);
                    focus_review = true;
                }
                if let Some(args) = &self.review {
                    ui.strong("Exact request");
                    ui.monospace(serde_json::to_string_pretty(args).unwrap_or_default());
                    if ui.button("Run reviewed request").clicked() {
                        let args = args.clone();
                        let reviewed_roles: Vec<_> = self
                            .roles
                            .iter()
                            .filter(|role| self.steps.iter().any(|step| step.role == role.name))
                            .cloned()
                            .collect();
                        let home = r.agent_home().root().to_path_buf();
                        let cwd = c.engine().cwd().to_path_buf();
                        let scope = scopes[self.scope];
                        self.review = None;
                        self.trusted = false;
                        if !c.active_tools().iter().any(|t| t == "subagent") {
                            self.output = "This conversation does not permit subagents.".into();
                            return;
                        }
                        let (tx, rx) = async_channel::bounded(1);
                        let cancel = CancellationToken::new();
                        let token = cancel.clone();
                        let cancelled = cancel.clone();
                        let engine = c.engine().clone();
                        let session = c.session_id();
                        let runtime = r.clone();
                        let conversation = c.clone();
                        let ctx = engine
                            .tool_environment(None)
                            .context(engine.cwd().to_path_buf())
                            .with_session(Some(&session))
                            .with_cancel(token);
                        self.running = Some((cancel, rx));
                        // This exact payload has been explicitly reviewed above. The
                        // tool still enforces scope, depth, budget and role trust.
                        let mut ctx = ctx;
                        ctx.mutations.policy = MutationPolicy::Execute;
                        engine.spawn(async move {
                            let current = tokio::task::spawn_blocking(move || {
                                let roles = discover_subagents(&home, &cwd, scope).agents;
                                reviewed_roles.iter().all(|role| roles.contains(role))
                            })
                            .await
                            .unwrap_or(false);
                            let mut text = if !current {
                                "Role definitions changed. Refresh and review the request again."
                                    .into()
                            } else {
                                match runtime.subagents().reviewed_tool(&conversation, &session) {
                                    Some(tool) if !cancelled.is_cancelled() => {
                                        tool_result_lines(&tool.execute(args, ctx).await).join("\n")
                                    }
                                    _ => "Subagent permission or session changed. Review the request again.".into(),
                                }
                            };
                            if cancelled.is_cancelled() {
                                text = "Subagent run cancelled.".into();
                            }
                            let _ = tx.send(text).await;
                        });
                    }
                    if ui.button("Cancel review").clicked() {
                        self.review = None;
                    }
                }
                if focus_review {
                    ui.scroll_to_cursor(Some(egui::Align::Center));
                }
            },
        );
        if !self.output.is_empty() {
            ui.separator();
            if ui.small_button("Copy result").clicked() {
                ui.ctx().copy_text(self.output.clone());
            }
            ui.monospace(&self.output);
        }
    }
}
