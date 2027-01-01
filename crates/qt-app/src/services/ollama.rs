//! Egui management surface for configured Ollama endpoints.
//!
//! Configuration writes use the runtime engine's blocking pool.  Model rows
//! come from the persisted catalog; live server requests remain owned by the
//! core provider refresh path.

use async_channel::{Receiver, Sender};
use qt_core::ollama::{
    InstanceKind, OllamaClient, OllamaInstance, configure_instance, normalize_base_url,
};

struct Edit {
    id: String,
    name: String,
    url: String,
    timeout: String,
    key: String,
    enabled: bool,
    compat: bool,
}

pub(super) struct Ollama {
    selected: Option<String>,
    add_id: String,
    add_url: String,
    add_name: String,
    add_compat: bool,
    pull_model: String,
    confirm_delete: Option<(OllamaInstance, String)>,
    edit: Option<Edit>,
    confirm_remove: Option<String>,
    model_query: String,
    command: String,
    notice: Option<String>,
    results: Receiver<Result<String, String>>,
    result_tx: Sender<Result<String, String>>,
}

impl Default for Ollama {
    fn default() -> Self {
        let (result_tx, results) = async_channel::unbounded();
        Self {
            selected: None,
            add_id: String::new(),
            add_url: "http://127.0.0.1:11434".into(),
            add_name: String::new(),
            add_compat: false,
            pull_model: String::new(),
            confirm_delete: None,
            edit: None,
            confirm_remove: None,
            model_query: String::new(),
            command: String::new(),
            notice: None,
            results,
            result_tx,
        }
    }
}

impl Ollama {
    /// Prefill this panel from the arguments of `/ollama`.
    pub(super) fn command(&mut self, args: &str) {
        self.command = args.trim().to_string();
        let mut words = args.split_whitespace();
        match words.next() {
            Some("add") => {
                self.add_id = words.next().unwrap_or_default().to_string();
                self.add_url = words.next().unwrap_or("http://127.0.0.1:11434").to_string();
            }
            Some(
                "configure" | "remove" | "status" | "models" | "running" | "info" | "pull" | "load"
                | "unload" | "delete",
            ) => {
                self.selected = words.next().map(str::to_string);
            }
            _ => {}
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, runtime: &qt_runtime::Runtime) {
        self.poll();
        let engine = runtime.engine().clone();
        let instances = match engine.settings().try_ollama_settings() {
            Ok(instances) => instances,
            Err(error) => {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("Invalid Ollama settings: {error:#}"),
                );
                return;
            }
        };
        if self.selected.is_none() {
            self.selected = instances.first().map(|instance| instance.id.clone());
        }
        if self.confirm_delete.as_ref().is_some_and(|(saved, _)| {
            self.selected.as_deref() != Some(saved.id.as_str())
                || !instances
                    .iter()
                    .any(|current| same_endpoint(saved, current))
        }) {
            self.confirm_delete = None;
        }
        let project_override = engine
            .project_settings_layer()
            .get("ollama")
            .and_then(|value| value.get("instances"))
            .is_some();
        if project_override {
            ui.weak("Endpoints are defined by this project's settings. Edit the project settings to change them.");
        }

        ui.horizontal_wrapped(|ui| {
            ui.strong("Ollama instances");
            if ui.small_button("Use local default").clicked() {
                self.selected = Some("local".into());
            }
        });
        if !self.command.is_empty() {
            ui.weak(format!("/ollama {}", self.command));
        }
        for instance in &instances {
            let selected = self.selected.as_deref() == Some(&instance.id);
            if ui
                .selectable_label(
                    selected,
                    format!("{} · {}", instance.label(), instance.base_url),
                )
                .clicked()
            {
                self.selected = Some(instance.id.clone());
            }
        }
        if instances.is_empty() {
            ui.weak("No configured endpoint. The local default is available without saving it.");
        }

        ui.separator();
        ui.collapsing("Add endpoint", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("ID");
                ui.text_edit_singleline(&mut self.add_id);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("URL");
                ui.text_edit_singleline(&mut self.add_url);
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.add_name);
            });
            ui.checkbox(&mut self.add_compat, "OpenAI-compatible endpoint");
            if ui
                .add_enabled(!project_override, egui::Button::new("Add instance"))
                .clicked()
            {
                self.add(runtime);
            }
        });

        let selected = self
            .selected
            .as_deref()
            .and_then(|id| instances.iter().find(|instance| instance.id == id))
            .cloned()
            .or_else(|| {
                (self.selected.as_deref() == Some("local")).then(OllamaInstance::local_default)
            });
        if let Some(instance) = selected {
            let implicit = !instances.iter().any(|item| item.id == instance.id);
            self.instance_ui(ui, runtime, instance, implicit);
        }
        if let Some(notice) = &self.notice {
            ui.separator();
            ui.label(notice);
        }
    }

    fn instance_ui(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &qt_runtime::Runtime,
        instance: OllamaInstance,
        implicit: bool,
    ) {
        ui.separator();
        ui.strong(instance.label());
        if implicit {
            ui.weak("Implicit local endpoint — save it explicitly to change its configuration.");
        }
        ui.label(if instance.enabled {
            "Enabled"
        } else {
            "Disabled"
        });
        ui.label(format!("Provider: {}", instance.provider_id()));
        ui.label(format!("Timeout: {} ms", instance.timeout_ms));
        let project_override = runtime
            .engine()
            .project_settings_layer()
            .get("ollama")
            .and_then(|value| value.get("instances"))
            .is_some();
        if ui
            .add_enabled(!project_override, egui::Button::new("Edit endpoint"))
            .clicked()
        {
            self.edit = Some(Edit {
                id: instance.id.clone(),
                name: instance.name.clone(),
                url: instance.base_url.clone(),
                timeout: instance.timeout_ms.to_string(),
                key: instance.api_key.clone().unwrap_or_default(),
                enabled: instance.enabled,
                compat: instance.kind == InstanceKind::OpenAiCompatible,
            });
        }
        if self
            .edit
            .as_ref()
            .is_some_and(|edit| edit.id == instance.id)
        {
            let mut save = false;
            let mut cancel = false;
            if let Some(edit) = self.edit.as_mut() {
                ui.label("Name");
                ui.text_edit_singleline(&mut edit.name);
                ui.label("URL");
                ui.text_edit_singleline(&mut edit.url);
                ui.label("Timeout (ms)");
                ui.text_edit_singleline(&mut edit.timeout);
                ui.label("API key");
                ui.add(egui::TextEdit::singleline(&mut edit.key).password(true));
                ui.checkbox(&mut edit.enabled, "Enabled");
                ui.checkbox(&mut edit.compat, "OpenAI-compatible endpoint");
                ui.horizontal(|ui| {
                    save = ui.button("Save endpoint").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            }
            if cancel {
                self.edit = None;
            }
            if save && let Some(edit) = self.edit.take() {
                let mut updated = instance.clone();
                let result = (|| -> anyhow::Result<()> {
                    configure_instance(
                        &mut updated,
                        "kind",
                        if edit.compat {
                            "openai-compatible"
                        } else {
                            "ollama"
                        },
                    )?;
                    if normalize_base_url(&edit.url) != updated.base_url {
                        configure_instance(&mut updated, "url", edit.url.trim())?;
                    }
                    configure_instance(
                        &mut updated,
                        "name",
                        if edit.name.trim().is_empty() {
                            edit.id.as_str()
                        } else {
                            edit.name.trim()
                        },
                    )?;
                    configure_instance(&mut updated, "timeout", &edit.timeout)?;
                    configure_instance(
                        &mut updated,
                        "key",
                        if edit.key.is_empty() { "-" } else { &edit.key },
                    )?;
                    updated.enabled = edit.enabled;
                    Ok(())
                })();
                match result {
                    Ok(()) if implicit => self.persist(
                        runtime,
                        move |settings| settings.add_ollama_instance(updated),
                        "Ollama instance saved.",
                    ),
                    Ok(()) => self.update(runtime, updated),
                    Err(error) => {
                        self.notice = Some(format!("Invalid endpoint: {error:#}"));
                        self.edit = Some(edit);
                    }
                }
            }
        }
        if !instance.enabled {
            ui.weak("Endpoint disabled. Enable it in Edit endpoint to run service operations.");
        }
        ui.add_enabled_ui(instance.enabled, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Version").clicked() {
                self.version(runtime, instance.clone());
            }
            if ui.button("Running").clicked() {
                self.running(runtime, instance.clone());
            }
            if ui.button("Refresh models").clicked() {
                self.refresh(runtime, instance.clone());
            }
        });
        if instance.kind.is_ollama() {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.model_query).hint_text("Model name"));
                let model = self.model_query.trim();
                if ui
                    .add_enabled(!model.is_empty(), egui::Button::new("Info"))
                    .clicked()
                {
                    self.show(runtime, instance.clone(), model.into());
                }
                if ui
                    .add_enabled(!model.is_empty(), egui::Button::new("Load"))
                    .clicked()
                {
                    self.set_loaded(runtime, instance.clone(), model.into(), true);
                }
                if ui
                    .add_enabled(!model.is_empty(), egui::Button::new("Unload"))
                    .clicked()
                {
                    self.set_loaded(runtime, instance.clone(), model.into(), false);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.pull_model).hint_text("Model to pull"));
                if ui.button("Pull").clicked() {
                    let model = self.pull_model.trim().to_string();
                    if model.is_empty() {
                        self.notice = Some("Enter a model name to pull.".into());
                    } else {
                        self.pull(runtime, instance.clone(), model);
                    }
                }
            });
        }
        ui.collapsing("Cached models", |ui| {
            if instance.models.is_empty() {
                ui.weak("No cached models. Use /model refresh or restart model discovery to query the endpoint.");
            }
            for model in &instance.models {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&model.name);
                    ui.weak(format!("context {} · max output {}", model.context_window, model.max_tokens));
                    if instance.kind.is_ollama() {
                        if ui.small_button("Info").clicked() {
                            self.show(runtime, instance.clone(), model.name.clone());
                        }
                        if ui.small_button("Load").clicked() {
                            self.set_loaded(runtime, instance.clone(), model.name.clone(), true);
                        }
                        if ui.small_button("Unload").clicked() {
                            self.set_loaded(runtime, instance.clone(), model.name.clone(), false);
                        }
                        if ui.small_button("Delete").clicked() {
                            self.confirm_delete = Some((instance.clone(), model.name.clone()));
                        }
                    }
                });
            }
        });
        if let Some((saved, model)) = self.confirm_delete.clone()
            && same_endpoint(&saved, &instance)
        {
            ui.colored_label(
                egui::Color32::YELLOW,
                format!("Delete {model} from {} ({})?", saved.id, saved.base_url),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Confirm delete").clicked() {
                    self.confirm_delete = None;
                    let valid = runtime.engine().settings().ollama_settings().iter()
                        .any(|current| same_endpoint(&saved, current) && current.enabled);
                    if valid && self.selected.as_deref() == Some(saved.id.as_str()) {
                        self.delete(runtime, saved, model);
                    } else {
                        self.notice = Some("Endpoint changed. Confirm deletion again.".into());
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_delete = None;
                }
            });
        }
        });
        if !implicit && !project_override && ui.button("Remove instance").clicked() {
            self.confirm_remove = Some(instance.id.clone());
        }
        if self.confirm_remove.as_ref() == Some(&instance.id) {
            ui.label("Remove this endpoint from settings?");
            ui.horizontal(|ui| {
                if ui.button("Confirm remove").clicked() {
                    self.remove(runtime, &instance.id);
                    self.confirm_remove = None;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_remove = None;
                }
            });
        }
    }

    fn add(&mut self, runtime: &qt_runtime::Runtime) {
        let id = self.add_id.trim().to_string();
        let url = self.add_url.trim().to_string();
        if id.is_empty() || url.is_empty() {
            self.notice = Some("ID and URL are required.".into());
            return;
        }
        let mut instance = if self.add_compat {
            OllamaInstance::openai_compatible(&id, &url)
        } else {
            OllamaInstance::new(&id, &url)
        };
        if !self.add_name.trim().is_empty() {
            instance.name = self.add_name.trim().to_string();
        }
        self.persist(
            runtime,
            move |settings| settings.add_ollama_instance(instance),
            "Ollama instance added.",
        );
        self.selected = Some(id);
        self.add_id.clear();
        self.add_name.clear();
    }

    fn update(&self, runtime: &qt_runtime::Runtime, mut instance: OllamaInstance) {
        instance.base_url = normalize_base_url(&instance.base_url);
        self.persist(
            runtime,
            move |settings| settings.update_ollama_instance(instance),
            "Ollama instance saved.",
        );
    }

    fn remove(&self, runtime: &qt_runtime::Runtime, id: &str) {
        let id = id.to_string();
        self.persist(
            runtime,
            move |settings| settings.remove_ollama_instance(&id).map(|_| ()),
            "Ollama instance removed.",
        );
    }

    fn version(&self, runtime: &qt_runtime::Runtime, instance: OllamaInstance) {
        let http = runtime.engine().http().clone();
        let tx = self.result_tx.clone();
        runtime.engine().spawn(async move {
            let result = OllamaClient::new(&http, &instance)
                .version()
                .await
                .map(|version| format!("Ollama version: {version}"))
                .map_err(|error| format!("Version check failed: {error:#}"));
            let _ = tx.send(result).await;
        });
    }

    fn running(&self, runtime: &qt_runtime::Runtime, instance: OllamaInstance) {
        let http = runtime.engine().http().clone();
        let tx = self.result_tx.clone();
        runtime.engine().spawn(async move {
            let result = OllamaClient::new(&http, &instance)
                .running()
                .await
                .map(|value| json_output("Running models", &value))
                .map_err(|error| format!("Running-model query failed: {error:#}"));
            let _ = tx.send(result).await;
        });
    }

    fn show(&self, runtime: &qt_runtime::Runtime, instance: OllamaInstance, model: String) {
        let http = runtime.engine().http().clone();
        let tx = self.result_tx.clone();
        runtime.engine().spawn(async move {
            let result = OllamaClient::new(&http, &instance)
                .show(&model)
                .await
                .map(|value| json_output(&format!("Model {model}"), &value))
                .map_err(|error| format!("Model info failed: {error:#}"));
            let _ = tx.send(result).await;
        });
    }

    fn set_loaded(
        &self,
        runtime: &qt_runtime::Runtime,
        instance: OllamaInstance,
        model: String,
        loaded: bool,
    ) {
        let http = runtime.engine().http().clone();
        let tx = self.result_tx.clone();
        runtime.engine().spawn(async move {
            let result = OllamaClient::new(&http, &instance)
                .set_loaded(&model, loaded)
                .await
                .map(|_| format!("{} {model}.", if loaded { "Loaded" } else { "Unloaded" }))
                .map_err(|error| format!("Model load request failed: {error:#}"));
            let _ = tx.send(result).await;
        });
    }

    fn refresh(&self, runtime: &qt_runtime::Runtime, instance: OllamaInstance) {
        let http = runtime.engine().http().clone();
        let engine = runtime.engine().clone();
        let worker_engine = engine.clone();
        let tx = self.result_tx.clone();
        engine.spawn(async move {
            let mut updated = instance;
            let result = match OllamaClient::new(&http, &updated).discover_models().await {
                Ok(models) => {
                    updated.models = models;
                    let count = updated.models.len();
                    persist_models(worker_engine, updated)
                        .await
                        .map(|_| format!("Refreshed {count} model(s)."))
                }
                Err(error) => Err(format!("Model refresh failed: {error:#}")),
            };
            let _ = tx.send(result).await;
        });
    }

    fn pull(&mut self, runtime: &qt_runtime::Runtime, instance: OllamaInstance, model: String) {
        let http = runtime.engine().http().clone();
        let engine = runtime.engine().clone();
        let worker_engine = engine.clone();
        let tx = self.result_tx.clone();
        engine.spawn(async move {
            let mut updated = instance;
            let models = async {
                let client = OllamaClient::new(&http, &updated);
                client.pull(&model).await?;
                let models = client.discover_models().await?;
                Ok::<_, anyhow::Error>(models)
            }
            .await
            .map_err(|error| format!("Pull failed: {error:#}"));
            let result = match models {
                Ok(models) => {
                    updated.models = models;
                    let count = updated.models.len();
                    persist_models(worker_engine, updated)
                        .await
                        .map(|_| format!("Pulled {model}; refreshed {count} model(s)."))
                }
                Err(error) => Err(error),
            };
            let _ = tx.send(result).await;
        });
        self.pull_model.clear();
    }

    fn delete(&self, runtime: &qt_runtime::Runtime, instance: OllamaInstance, model: String) {
        let http = runtime.engine().http().clone();
        let engine = runtime.engine().clone();
        let worker_engine = engine.clone();
        let tx = self.result_tx.clone();
        engine.spawn(async move {
            let mut updated = instance;
            let models = async {
                let client = OllamaClient::new(&http, &updated);
                client.delete(&model).await?;
                let models = client.discover_models().await?;
                Ok::<_, anyhow::Error>(models)
            }
            .await
            .map_err(|error| format!("Delete failed: {error:#}"));
            let result = match models {
                Ok(models) => {
                    updated.models = models;
                    persist_models(worker_engine, updated)
                        .await
                        .map(|_| format!("Deleted {model}."))
                }
                Err(error) => Err(error),
            };
            let _ = tx.send(result).await;
        });
    }

    fn persist<F>(&self, runtime: &qt_runtime::Runtime, change: F, message: &'static str)
    where
        F: FnOnce(&mut qt_core::Settings) -> anyhow::Result<()> + Send + 'static,
    {
        if runtime
            .engine()
            .project_settings_layer()
            .get("ollama")
            .and_then(|value| value.get("instances"))
            .is_some()
        {
            let _ = self.result_tx.try_send(Err("Project settings control these endpoints. Edit the project settings to change them.".into()));
            return;
        }
        let engine = runtime.engine().clone();
        let worker_engine = engine.clone();
        let tx = self.result_tx.clone();
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let mut changed = Ok(());
                let saved = worker_engine.update_settings(|settings| changed = change(settings));
                changed.and(saved)
            })
            .await
            .map_err(|error| format!("Ollama settings worker stopped: {error}"))
            .and_then(|result| {
                result.map_err(|error| format!("Could not save Ollama settings: {error:#}"))
            })
            .map(|_| message.into());
            let _ = tx.send(result).await;
        });
    }

    fn poll(&mut self) {
        while let Ok(result) = self.results.try_recv() {
            self.notice = Some(result.unwrap_or_else(|error| error));
        }
    }
}

async fn persist_models(engine: qt_core::Engine, instance: OllamaInstance) -> Result<(), String> {
    if engine
        .project_settings_layer()
        .get("ollama")
        .and_then(|value| value.get("instances"))
        .is_some()
    {
        return Err(
            "Project settings control these endpoints. The model cache was not saved.".into(),
        );
    }
    tokio::task::spawn_blocking(move || {
        let mut changed = Ok(());
        let saved = engine.update_settings(|settings| {
            changed = (|| {
                let instances = settings.try_ollama_settings()?;
                let current = instances
                    .into_iter()
                    .find(|item| item.id.eq_ignore_ascii_case(&instance.id));
                if current.is_none()
                    && instance.id == "local"
                    && instance.base_url == OllamaInstance::local_default().base_url
                    && instance.kind == InstanceKind::Ollama
                {
                    return settings.add_ollama_instance(instance);
                }
                let current = current.ok_or_else(|| anyhow::anyhow!("Endpoint was removed"))?;
                anyhow::ensure!(
                    current.base_url == instance.base_url
                        && current.kind == instance.kind
                        && current.enabled
                        && current.api_key == instance.api_key,
                    "Endpoint changed while the request was running"
                );
                let mut current = current;
                current.models = instance.models;
                settings.update_ollama_instance(current)
            })();
        });
        changed.and(saved)
    })
    .await
    .map_err(|error| format!("Model settings worker stopped: {error}"))?
    .map_err(|error| format!("Could not save model list: {error:#}"))
}

fn json_output(title: &str, value: &serde_json::Value) -> String {
    const MAX_LINES: usize = 100;
    let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    let lines: Vec<_> = pretty.lines().take(MAX_LINES).collect();
    let mut output = format!("{title}\n{}", lines.join("\n"));
    if pretty.lines().count() > MAX_LINES {
        output.push_str("\n… output truncated");
    }
    output
}

fn same_endpoint(a: &OllamaInstance, b: &OllamaInstance) -> bool {
    a.id == b.id
        && a.base_url == b.base_url
        && a.kind == b.kind
        && a.api_key == b.api_key
        && a.enabled == b.enabled
        && a.timeout_ms == b.timeout_ms
}
