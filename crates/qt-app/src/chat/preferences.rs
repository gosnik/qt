//! Egui preferences and slash-command selectors for one conversation.
//!
//! All file-backed operations are sent to the engine runtime and reported on
//! a channel polled by [`Preferences::ui`], so drawing never waits on disk.

mod catalog;
pub(crate) use catalog::ProjectCatalog;
mod general;
mod oauth;
mod picker;
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use qt_core::{
    Conversation,
    auth::logout,
    provider::{ModelInfo, ThinkingLevel},
    slash::SlashAction,
};
use qt_runtime::qt_extensions::packages::ResourceKind;

type ResourceItems = Vec<qt_runtime::package_resources::PackageResourceItem>;

#[derive(Clone)]
enum View {
    Settings {
        target: Option<String>,
    },
    Theme,
    Login {
        provider: Option<String>,
    },

    ScopedModels {
        enabled: Vec<String>,
        search: String,
    },
    Thinking {
        current: ThinkingLevel,
        levels: Vec<ThinkingLevel>,
    },
    Tools {
        filter: String,
        tools: Vec<(String, String, bool)>,
    },
    Resources {
        kind: ResourceKind,
        filter: String,
    },
}

/// A non-modal section rendered by `Chat` inside its existing scroll area.
pub(super) struct Preferences {
    flow: Option<oauth::Flow>,
    pub(super) command: Option<String>,
    runtime: qt_runtime::Runtime,
    conversation: Arc<Conversation>,
    view: Option<View>,
    api_provider: String,
    api_key: String,
    key_visible: bool,
    notice: Option<String>,
    tool_update: Option<Receiver<Result<(), String>>>,
    saving: Option<Receiver<Result<String, String>>>,
    zoom_preview: Option<f32>,
    zoom_drag: Option<[f32; 3]>,
    font_filters: [String; 2],
    picker: picker::Picker,
    pub(super) project_catalog: ProjectCatalog,
    listing: Arc<catalog::Listing>,
    discovering: bool,
    resources: Option<ResourceItems>,
    results: Receiver<Result<String, String>>,
    result_tx: Sender<Result<String, String>>,
    resource_results: Option<Receiver<Result<ResourceItems, String>>>,
}

impl Preferences {
    pub(super) fn new(
        runtime: qt_runtime::Runtime,
        conversation: Arc<Conversation>,
        project_catalog: ProjectCatalog,
    ) -> Self {
        let (result_tx, results) = async_channel::unbounded();
        Self {
            runtime,
            conversation,
            view: Some(View::Settings { target: None }),
            flow: None,
            command: None,
            api_provider: "anthropic".into(),
            api_key: String::new(),
            key_visible: false,
            notice: None,
            tool_update: None,
            saving: None,
            zoom_preview: None,
            zoom_drag: None,
            font_filters: Default::default(),
            picker: Default::default(),
            project_catalog,
            listing: Arc::default(),
            discovering: false,
            resources: None,
            results,
            result_tx,
            resource_results: None,
        }
    }

    pub(super) fn finish_accounts_frame(&mut self) {
        if !std::mem::take(&mut self.key_visible) {
            self.api_key.clear();
        }
    }

    pub(super) fn action(&mut self, action: SlashAction) {
        // A slash command can retarget Accounts without drawing the picker.
        if !matches!(action, SlashAction::SelectModel { .. }) {
            self.api_key.clear();
        }
        self.resources = None;
        self.resource_results = None;
        match action {
            SlashAction::Login { provider } => {
                if let Some(provider) = &provider {
                    self.api_provider = provider.clone();
                }
                self.view = Some(View::Login { provider });
            }
            SlashAction::Logout { provider } => {
                if let Some(provider) = &provider {
                    self.api_provider = provider.clone();
                }
                self.view = Some(View::Login {
                    provider: provider.clone(),
                });
                if provider.is_some() {
                    self.logout(provider);
                } else {
                    self.notice = Some("Select the provider to log out.".into());
                }
            }
            SlashAction::SelectModel { search } => {
                self.picker.request = Some(search.unwrap_or_default());
            }
            SlashAction::SelectScopedModels { enabled } => {
                self.sync_models(false);
                self.view = Some(View::ScopedModels {
                    enabled,
                    search: String::new(),
                });
            }
            SlashAction::SelectThinking { current, levels } => {
                self.view = Some(View::Thinking { current, levels });
            }
            SlashAction::SelectTools { filter, tools } => {
                self.view = Some(View::Tools {
                    filter: filter.unwrap_or_default(),
                    tools,
                });
            }
            SlashAction::OpenSettings { target } => {
                self.view = Some(if matches!(target.as_deref(), Some("theme" | "themes")) {
                    View::Theme
                } else {
                    View::Settings { target }
                });
            }
            SlashAction::OpenPackageResources { kind, filter } => {
                let Some(kind) = ResourceKind::parse(&kind) else {
                    self.notice = Some(format!("Unknown package resource type: {kind}"));
                    return;
                };
                self.view = Some(View::Resources {
                    kind,
                    filter: filter.unwrap_or_default(),
                });
                self.load_resources(kind);
            }
            _ => {}
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        ui.horizontal_wrapped(|ui| {
            for (title, cmd) in [
                ("General", "settings"),
                ("Accounts", "login"),
                ("Model", "model"),
                ("Scope", "scoped-models"),
                ("Thinking", "thinking"),
                ("Tools", "tools"),
                ("Extensions", "extensions"),
                ("Skills", "skills"),
                ("Prompts", "prompts"),
                ("Themes", "themes"),
            ] {
                if ui.button(title).clicked() {
                    self.command = Some(format!("/{cmd}"));
                }
            }
        });
        if let Some(flow) = &mut self.flow
            && let Some(message) = flow.ui(ui)
        {
            self.notice = Some(message);
            self.flow = None;
        }
        let Some(mut view) = self.view.take() else {
            return;
        };
        let mut close = false;
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Preferences");
                if ui.small_button("Close").clicked() {
                    close = true;
                }
            });
            if self.saving.is_some()
                && matches!(
                    view,
                    View::Settings { .. }
                        | View::Theme
                        | View::ScopedModels { .. }
                        | View::Thinking { .. }
                        | View::Resources { .. }
                )
            {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Saving…");
                });
                ui.disable();
            }
            match &mut view {
                View::Settings { target } => self.settings_ui(ui, target.as_deref()),
                View::Theme => self.theme_ui(ui),
                View::Login { provider } => self.login_ui(ui, provider.as_deref()),
                View::ScopedModels { enabled, search } => {
                    self.scoped_models_ui(ui, enabled, search)
                }
                View::Thinking { current, levels } => self.thinking_ui(ui, current, levels),
                View::Tools { filter, tools } => self.tools_ui(ui, filter, tools),
                View::Resources { kind, filter } => {
                    if *kind == ResourceKind::Themes {
                        self.theme_ui(ui);
                        ui.separator();
                    }
                    self.resources_ui(ui, *kind, filter);
                }
            }
            if let Some(notice) = &self.notice {
                ui.separator();
                ui.label(notice);
            }
        });
        if close {
            self.api_key.clear();
            self.flow = None;
        } else {
            self.view = Some(view);
        }
    }

    fn sync_models(&mut self, force: bool) {
        let (listing, pending) = self.project_catalog.view(self.conversation.engine(), force);
        self.discovering = pending;
        let changed = !Arc::ptr_eq(&listing, &self.listing);
        if changed || self.picker.projection_changed(&self.conversation) {
            self.picker
                .catalog(&listing.models, &self.conversation, listing.status.clone());
            self.listing = listing;
        }
    }

    // Keep only one preferences write in flight. A later click must read
    // the saved value, including updates made by another project window.
    fn save_preference(
        &mut self,
        ui: &egui::Ui,
        work: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
    ) {
        if self.saving.is_some() {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.saving = Some(rx);
        self.notice = None;
        let ctx = ui.ctx().clone();
        self.conversation.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(work)
                .await
                .map_err(|e| format!("Preferences worker stopped: {e}"))
                .and_then(|r| r.map_err(|e| format!("Could not save settings: {e:#}")));
            let _ = tx.try_send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.saving {
            let result = match rx.try_recv() {
                Ok(result) => Some(result.unwrap_or_else(|e| e)),
                Err(async_channel::TryRecvError::Closed) => Some("Settings worker stopped.".into()),
                Err(async_channel::TryRecvError::Empty) => None,
            };
            if let Some(message) = result {
                self.saving = None;
                self.zoom_preview = None;
                self.notice = Some(message);
                if let Some(View::Resources { kind, .. }) = &self.view {
                    self.load_resources(*kind);
                }
                match &mut self.view {
                    Some(View::ScopedModels { enabled, .. }) => {
                        *enabled = self.conversation.engine().settings().enabled_models()
                    }
                    Some(View::Thinking { current, .. }) => *current = self.conversation.thinking(),
                    _ => {}
                }
            }
        }
        while let Ok(result) = self.results.try_recv() {
            self.notice = Some(match result {
                Ok(message) => message,
                Err(error) => error,
            });
        }
        if let Some(rx) = &self.resource_results {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(async_channel::TryRecvError::Empty) => return,
                Err(async_channel::TryRecvError::Closed) => Err("Resource worker stopped.".into()),
            };
            self.resource_results = None;
            self.resources = Some(result.unwrap_or_else(|message| {
                self.notice = Some(message);
                Vec::new()
            }));
        }
    }

    fn login_ui(&mut self, ui: &mut egui::Ui, requested: Option<&str>) {
        self.key_visible = true;
        if requested.is_some() {
            ui.label(format!("Login for {}", self.api_provider));
        }
        ui.label("API keys are stored in auth.json; environment credentials remain unchanged.");
        egui::ComboBox::from_id_salt("preferences-api-provider")
            .selected_text(&self.api_provider)
            .show_ui(ui, |ui| {
                for (id, label) in qt_core::provider::KEYED_PROVIDERS {
                    if ui
                        .selectable_value(&mut self.api_provider, id.to_string(), label)
                        .changed()
                    {
                        self.api_key.clear();
                        self.notice = None;
                    }
                }
            });
        ui.horizontal_wrapped(|ui| {
            secret_field(ui, &mut self.api_key, &self.api_provider, "API key");
            if ui
                .add_enabled(
                    !self.api_key.trim().is_empty(),
                    egui::Button::new(
                        if self
                            .conversation
                            .engine()
                            .has_stored_oauth(&self.api_provider)
                        {
                            "Replace sign-in with key"
                        } else {
                            "Save key"
                        },
                    ),
                )
                .clicked()
            {
                let engine = self.conversation.engine().clone();
                let worker_engine = engine.clone();
                let provider = self.api_provider.clone();
                let key = std::mem::take(&mut self.api_key);
                let saved = format!("API key saved for {provider}.");
                let tx = self.result_tx.clone();
                engine.spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        worker_engine.set_api_key(&provider, &key)
                    })
                    .await
                    .map_err(|error| format!("Credential worker stopped: {error}"))
                    .and_then(|result| {
                        result.map_err(|error| format!("Could not save API key: {error:#}"))
                    })
                    .map(|_| saved);
                    let _ = tx.send(result).await;
                });
            }
        });
        ui.separator();
        for oauth in qt_core::auth::oauth::OAUTH_PROVIDERS {
            let status = self.conversation.engine().auth_status_label(oauth.id);
            ui.horizontal_wrapped(|ui| {
                ui.label(oauth.name);
                ui.weak(status);
                if ui
                    .add_enabled(self.flow.is_none(), egui::Button::new("Sign in"))
                    .clicked()
                {
                    self.notice = None;
                    self.flow = Some(oauth::Flow::new(
                        self.conversation.engine(),
                        oauth.id.to_owned(),
                    ));
                }
                if ui.small_button("Log out").clicked() {
                    self.logout(Some(oauth.id.to_string()));
                }
            });
        }
        if ui.button("Log out selected API provider").clicked() {
            self.logout(Some(self.api_provider.clone()));
        }
    }

    fn scoped_models_ui(&mut self, ui: &mut egui::Ui, enabled: &[String], search: &mut String) {
        ui.label("An empty scope enables every available model.");
        ui.text_edit_singleline(search);
        let needle = search.to_ascii_lowercase();
        self.sync_models(false);
        if ui
            .add_enabled(!self.discovering, egui::Button::new("Refresh models"))
            .clicked()
        {
            self.sync_models(true);
        }
        if self.discovering {
            ui.spinner();
        } else if !self.listing.status.is_empty() {
            ui.weak(&self.listing.status);
        }
        let mut models = self.listing.models.clone();
        models.sort_by(|a, b| a.provider.cmp(&b.provider).then_with(|| a.id.cmp(&b.id)));
        let all: Vec<String> = models
            .iter()
            .map(|model| model.model_ref().to_string())
            .collect();
        if self
            .conversation
            .engine()
            .project_settings_layer()
            .contains_key("enabledModels")
        {
            ui.weak("This project overrides the global model scope.");
            ui.disable();
        }
        let scope = qt_core::model_scope::resolve_model_scope(enabled, &models);
        let mut proposed = None;
        for model in models.iter().filter(|model| matches_model(model, &needle)) {
            let spec = model.model_ref().to_string();
            let mut checked = enabled.is_empty() || scope.contains(&model.model_ref());
            let inherited = checked && !enabled.is_empty() && !enabled.contains(&spec);
            let last = checked
                && if enabled.is_empty() {
                    all.len() <= 1
                } else {
                    scope.models.len() <= 1
                };
            let response = ui.add_enabled(
                !inherited && !last,
                egui::Checkbox::new(&mut checked, spec.clone()),
            );
            if inherited {
                response.on_disabled_hover_text(
                    "Included by a model pattern. Edit the pattern in settings to change it.",
                );
            } else if last {
                response.on_disabled_hover_text(
                    "Keep at least one model selected, or choose Enable all models.",
                );
            } else if response.changed() {
                let mut next = if enabled.is_empty() {
                    all.clone()
                } else {
                    enabled.to_vec()
                };
                next.retain(|item| item != &spec);
                if checked {
                    next.push(spec);
                }
                if !next.is_empty() {
                    proposed = Some(next);
                }
            }
        }
        if ui.small_button("Enable all models").clicked() && !enabled.is_empty() {
            proposed = Some(Vec::new());
        }
        if let Some(patterns) = proposed {
            let engine = self.conversation.engine().clone();
            let previous = enabled.to_vec();
            self.save_preference(ui, move || {
                let mut stale = false;
                let result = engine.try_update_settings(|latest| {
                    stale = latest.enabled_models() != previous;
                    anyhow::ensure!(
                        !stale,
                        "Model scope changed elsewhere. Check the latest selection and retry."
                    );
                    latest.set_enabled_models(&patterns);
                    Ok(())
                });
                if stale {
                    engine.reload_settings();
                }
                result?;
                Ok("Model scope saved.".into())
            });
        }
    }

    fn thinking_ui(
        &mut self,
        ui: &mut egui::Ui,
        current: &mut ThinkingLevel,
        levels: &[ThinkingLevel],
    ) {
        for level in levels {
            if ui
                .selectable_label(*current == *level, level.as_str())
                .clicked()
            {
                let conversation = self.conversation.clone();
                let expected = conversation.model();
                let level = *level;
                self.save_preference(ui, move || {
                    anyhow::ensure!(
                        conversation.model() == expected,
                        "The active model changed. Reopen Thinking."
                    );
                    conversation.set_thinking(level);
                    Ok(format!(
                        "Thinking set to {}.",
                        conversation.thinking().as_str()
                    ))
                });
            }
        }
    }

    pub(super) fn showing_tools(&self) -> bool {
        matches!(self.view, Some(View::Tools { .. }))
    }

    fn tools_ui(
        &mut self,
        ui: &mut egui::Ui,
        filter: &mut String,
        tools: &mut [(String, String, bool)],
    ) {
        if let Some(rx) = &self.tool_update {
            match rx.try_recv() {
                Ok(result) => {
                    self.notice = Some(
                        result
                            .err()
                            .unwrap_or_else(|| "Tool selection saved.".into()),
                    );
                    self.tool_update = None;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.notice = Some("Tool update stopped.".into());
                    self.tool_update = None;
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50));
                }
            }
        }
        let active = self.conversation.active_tools();
        let available = self.conversation.tool_set();
        let names: Vec<_> = available.iter().map(|t| t.name().to_string()).collect();
        let count = names.iter().filter(|name| active.contains(name)).count();
        ui.strong(format!("{count} of {} tools enabled", names.len()));
        ui.weak(
            "Applies to this conversation’s next request. Bulk actions include filtered tools.",
        );
        let mut change = None;
        ui.add_enabled_ui(self.tool_update.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Enable all").clicked() {
                    change = Some(names.clone());
                }
                if ui.button("Disable all").clicked() {
                    change = Some(Vec::new());
                }
            });
            ui.text_edit_singleline(filter);
            let needle = filter.to_lowercase();
            for (name, description, enabled) in tools {
                if !names.contains(name)
                    || !(name.to_lowercase().contains(&needle)
                        || description.to_lowercase().contains(&needle))
                {
                    continue;
                }
                *enabled = active.contains(name);
                if ui.checkbox(enabled, name.as_str()).changed() {
                    change = Some(
                        names
                            .iter()
                            .filter(|n| {
                                if *n == name {
                                    *enabled
                                } else {
                                    active.contains(n)
                                }
                            })
                            .cloned()
                            .collect(),
                    );
                }
                ui.weak(description);
            }
        });
        if let Some(selection) = change {
            let c = self.conversation.clone();
            let (tx, rx) = async_channel::bounded(1);
            self.tool_update = Some(rx);
            let context = ui.ctx().clone();
            self.conversation.engine().spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let now: Vec<_> = c.tool_set().iter().map(|t| t.name().to_string()).collect();
                    anyhow::ensure!(
                        now == names && c.active_tools() == active,
                        "Tools changed. Review the current list and try again."
                    );
                    c.set_active_tools(&selection)
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result.map_err(|err| format!("{err:#}")));
                let _ = tx.send(result).await;
                context.request_repaint();
            });
        }
    }

    fn resources_ui(&mut self, ui: &mut egui::Ui, kind: ResourceKind, filter: &mut String) {
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(filter);
            if ui.small_button("Refresh list").clicked() {
                self.load_resources(kind);
            }
        });
        let needle = filter.to_ascii_lowercase();
        let Some(items) = self.resources.clone() else {
            ui.spinner();
            ui.label("Loading package resources…");
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        if items.iter().any(|item| item.enabled != item.configured) {
            ui.weak("Checkboxes show saved settings. Run /reload to refresh the active resources.");
        }
        for item in items
            .into_iter()
            .filter(|item| resource_matches(item, &needle))
        {
            ui.horizontal_wrapped(|ui| {
                let mut enabled = item.configured;
                let response = ui.add_enabled(
                    item.can_toggle,
                    egui::Checkbox::new(&mut enabled, &item.label),
                );
                if response.changed() {
                    let runtime = self.runtime.clone();
                    let resource = item.clone();
                    self.save_preference(ui, move || {
                        runtime
                            .toggle_package_resource(&resource, enabled)
                            .map_err(anyhow::Error::msg)
                    });
                }
                if item.enabled != item.configured {
                    ui.weak(if item.enabled {
                        "Still loaded"
                    } else {
                        "Not loaded"
                    });
                } else {
                    ui.weak(item.state_label());
                }
            });
            ui.weak(&item.description);
        }
    }

    fn load_resources(&mut self, kind: ResourceKind) {
        // Replace the receiver on every request, including same-kind reloads.
        // A late completion cannot populate another resource category.
        self.resources = None;
        let runtime = self.runtime.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.resource_results = Some(rx);
        self.conversation.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || runtime.package_resource_items(kind))
                .await
                .map_err(|error| format!("Resource worker stopped: {error}"))
                .and_then(|result| {
                    result.map_err(|error| format!("Could not load resources: {error}"))
                });
            let _ = tx.send(result).await;
        });
    }

    fn logout(&mut self, provider: Option<String>) {
        self.api_key.clear();
        let provider = provider.unwrap_or_else(|| self.api_provider.clone());
        if self
            .flow
            .as_ref()
            .is_some_and(|flow| flow.provider == provider)
        {
            self.flow = None;
        }
        let home = self.conversation.engine().home().clone();
        let engine = self.conversation.engine().clone();
        let worker_engine = engine.clone();
        let tx = self.result_tx.clone();
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let removed = logout(&home, &provider)?;
                worker_engine.reload_auth()?;
                Ok::<_, anyhow::Error>(removed)
            })
            .await
            .map_err(|error| format!("Credential worker stopped: {error}"))
            .and_then(|result| result.map_err(|error| format!("Could not log out: {error:#}")))
            .map(|removed| {
                if removed {
                    "Logged out.".into()
                } else {
                    "No stored credential.".into()
                }
            });
            let _ = tx.send(result).await;
        });
    }
}

// Password masking only affects presentation. Keep secrets out of egui's
// per-widget undo history, which otherwise survives closing and reopening.
fn secret_field(ui: &mut egui::Ui, text: &mut String, provider: &str, hint: &str) {
    let mut field = egui::TextEdit::singleline(text)
        .id_salt((hint, provider))
        .password(true)
        .hint_text(hint)
        .show(ui);
    field.state.clear_undoer();
    field.state.store(ui.ctx(), field.response.id);
}

fn matches_model(model: &ModelInfo, needle: &str) -> bool {
    needle.is_empty()
        || model.provider.to_ascii_lowercase().contains(needle)
        || model.id.to_ascii_lowercase().contains(needle)
        || model.name.to_ascii_lowercase().contains(needle)
}

fn resource_matches(
    item: &qt_runtime::package_resources::PackageResourceItem,
    needle: &str,
) -> bool {
    needle.is_empty()
        || item.label.to_ascii_lowercase().contains(needle)
        || item.description.to_ascii_lowercase().contains(needle)
        || item.id.to_ascii_lowercase().contains(needle)
}
