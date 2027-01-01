use super::*;
use qt_core::workflow::Operation;
use qt_core::workflow::providers::PROMPT_WRITER;

#[derive(Clone, Copy)]
pub(super) enum ModelTask {
    Image,
    Reconstruction,
    Turnaround,
}

impl ModelTask {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Image => "Generate image",
            Self::Reconstruction => "Reconstruct 3D",
            Self::Turnaround => "Calibrated turnaround",
        }
    }

    fn accepts(self, choice: &ModelChoice) -> bool {
        match self {
            Self::Image => choice
                .schema
                .outputs
                .values()
                .any(|port| port.value.kind == "image"),
            Self::Reconstruction => {
                choice
                    .schema
                    .outputs
                    .values()
                    .any(|port| port.value.kind == "mesh")
                    && choice.schema.inputs.values().any(|port| {
                        matches!(port.value.kind.as_str(), "image" | "calibrated_views")
                    })
            }
            Self::Turnaround => {
                choice.schema.inputs.get("views").is_some_and(|port| {
                    port.value.kind == "calibrated_views"
                        && port.value.formats.contains(turnaround::BUNDLE_MIME)
                }) && choice.schema.outputs.get("mesh").is_some_and(|port| {
                    port.value.kind == "mesh" && port.value.formats.contains("model/gltf-binary")
                })
            }
        }
    }
}

pub(super) struct NewModel {
    task: ModelTask,
    position: Position,
    choice: Option<ModelChoice>,
}

pub(super) fn openrouter(engine: &Engine) -> Result<OpenRouterImages> {
    if let Some(provider) = engine.provider("openrouter") {
        // A workflow adapter has a different wire schema from an agent turn.
        // Profiles with an agent request filter need explicit workflow support.
        ensure!(
            provider.request_filter.is_none(),
            "This OpenRouter profile requires a request filter that image workflows cannot apply"
        );
        OpenRouterImages::new(&provider.base_url, provider.api_key)
    } else {
        OpenRouterImages::new("https://openrouter.ai/api/v1", None)
    }
}

impl Project {
    pub(super) fn open_task(&mut self, task: ModelTask, position: Position) {
        self.selected = None;
        self.selected_link = None;
        self.linking = None;
        self.pending_link = None;
        self.pending_model = None;
        self.new_model = Some(NewModel {
            task,
            position,
            choice: None,
        });
    }

    pub(super) fn new_model_ui(&mut self, ui: &mut Ui, engine: &Engine) {
        let Some(mut draft) = self.new_model.take() else {
            return;
        };
        ui.strong(draft.task.label());
        if let Some(choice) = &draft.choice {
            let node = presets::node(
                draft.task.label(),
                choice.operation.clone(),
                choice.schema.clone(),
            );
            ui.label(&choice.label);
            super::inspector::schema_preview(ui, &node);
            let action = match draft.task {
                ModelTask::Turnaround => "Add preset",
                _ => "Add model",
            };
            if ui.button(action).clicked() {
                if matches!(draft.task, ModelTask::Turnaround) {
                    if let Err(error) = self.add_turnaround(node, draft.position) {
                        self.error(error.to_string());
                    }
                } else {
                    self.add(node, draft.position);
                }
                return;
            }
            if ui.button("Choose another model").clicked() {
                draft.choice = None;
            }
        } else {
            draft.choice = match draft.task {
                ModelTask::Image => self.image_model_ui(ui, engine, Some(draft.task)),
                ModelTask::Reconstruction | ModelTask::Turnaround => {
                    self.plex_model_ui(ui, engine, Some(draft.task))
                }
            };
        }
        if !ui.button("Cancel").clicked() {
            self.new_model = Some(draft);
        }
    }

    pub(super) fn connections_ui(&mut self, ui: &mut Ui, engine: &Engine, id: &str) {
        ui.collapsing("Live models", |ui| {
            ui.menu_button("Load prompt writer models", |ui| {
                let profiles = engine.workflow_prompt_profiles();
                if profiles.is_empty() {
                    ui.weak("Connect OpenRouter, OpenAI, or ChatGPT Codex in qt to load models.");
                }
                for (connection, label) in profiles {
                    if ui.button(label).clicked() {
                        self.clear_model_review(&connection);
                        let client = engine.clone();
                        self.fetch(ui.ctx(), engine, async move {
                            let choices = client.workflow_prompt_models(&connection).await?;
                            Ok(Update::PromptChoices(connection, choices))
                        });
                        ui.close();
                    }
                }
            });
            if let Some((_, choices)) = &self.prompt_choices
                && !choices.is_empty()
            {
                egui::ComboBox::from_id_salt("workflow-prompt-writers")
                    .selected_text("Prompt writer models")
                    .show_ui(ui, |ui| {
                        for choice in choices {
                            if ui.button(&choice.label).clicked() {
                                self.pending_model = Some((id.into(), choice.clone()));
                                ui.close();
                            }
                        }
                    });
            }
            if let Some(choice) = self.image_model_ui(ui, engine, None) {
                self.pending_model = Some((id.into(), choice));
            }
            if let Some(choice) = self.plex_model_ui(ui, engine, None) {
                self.pending_model = Some((id.into(), choice));
            }
        });
    }

    fn image_model_ui(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        task: Option<ModelTask>,
    ) -> Option<ModelChoice> {
        if ui.button("Load OpenRouter image catalog").clicked() {
            self.clear_model_review("openrouter");
            match openrouter(engine) {
                Ok(client) => self.fetch(ui.ctx(), engine, async move {
                    client.catalog().await.map(Update::ImageCatalog)
                }),
                Err(error) => self.error(format!("{error:#}")),
            }
        }
        let mut load = None;
        if !self.image_catalog.is_empty() {
            egui::ComboBox::from_id_salt("workflow-openrouter-catalog")
                .selected_text("OpenRouter image models")
                .show_ui(ui, |ui| {
                    for model in &self.image_catalog {
                        if ui.button(&model.label).clicked() {
                            load = Some(model.clone());
                            ui.close();
                        }
                    }
                });
        }
        if let Some(model) = load {
            self.clear_model_review("openrouter");
            self.image_endpoints = None;
            match openrouter(engine) {
                Ok(client) => self.fetch(ui.ctx(), engine, async move {
                    let endpoints = client.endpoints(&model).await?;
                    Ok(Update::ImageEndpoints(model.id, endpoints))
                }),
                Err(error) => self.error(format!("{error:#}")),
            }
        }
        self.image_endpoints
            .as_ref()
            .and_then(|(_, catalog)| catalog_ui(ui, "OpenRouter endpoints", catalog, task))
    }

    fn plex_model_ui(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        task: Option<ModelTask>,
    ) -> Option<ModelChoice> {
        ui.label("Plex gateway");
        let url_changed = ui
            .text_edit_singleline(&mut self.gateway.endpoint)
            .changed();
        if url_changed {
            self.gateway.api_key.clear();
        }
        let token_changed = ui
            .add(
                egui::TextEdit::singleline(&mut self.gateway.api_key)
                    .password(true)
                    .hint_text("Gateway API key"),
            )
            .changed();
        if url_changed || token_changed {
            self.plex_catalog = None;
            self.clear_model_review("plex");
        }
        if ui.button("Load Plex models").clicked() {
            self.clear_model_review("plex");
            let adapter = PlexModels::new(self.gateway.clone());
            self.fetch(ui.ctx(), engine, async move {
                adapter.catalog().await.map(Update::PlexCatalog)
            });
        }
        self.plex_catalog
            .as_ref()
            .and_then(|catalog| catalog_ui(ui, "Plex models", catalog, task))
    }

    pub(super) fn current_catalog_ui(&mut self, ui: &mut Ui, id: &str, node: &Node) {
        let Operation::Model {
            connection,
            model,
            operation,
        } = &node.operation
        else {
            return;
        };
        let choices = match (connection.as_str(), operation.as_str()) {
            ("openrouter", route) if route.starts_with("images/") => self
                .image_endpoints
                .as_ref()
                .filter(|(loaded, _)| loaded == model)
                .map(|(_, catalog)| catalog.choices.as_slice()),
            ("plex", _) => self
                .plex_catalog
                .as_ref()
                .map(|catalog| catalog.choices.as_slice()),
            (_, PROMPT_WRITER) => self
                .prompt_choices
                .as_ref()
                .filter(|(loaded, _)| loaded == connection)
                .map(|(_, choices)| choices.as_slice()),
            _ => None,
        };
        if let Some(choices) = choices {
            match choices
                .iter()
                .find(|choice| choice.operation == node.operation)
            {
                Some(choice) if choice.schema != node.schema => {
                    ui.label("The catalog reports changed ports or settings.");
                    if ui.button("Review updated schema").clicked() {
                        self.pending_model = Some((id.into(), choice.clone()));
                    }
                }
                None => {
                    ui.label(
                        "The loaded catalog no longer supplies this operation's workflow contract.",
                    );
                }
                _ => {}
            }
        }
    }

    fn clear_model_review(&mut self, profile: &str) {
        if let Some((_, choice)) = &self.pending_model
            && matches!(&choice.operation, Operation::Model { connection, .. } if connection == profile)
        {
            self.pending_model = None;
        }
    }

    fn fetch(
        &mut self,
        ctx: &EguiContext,
        engine: &Engine,
        request: impl std::future::Future<Output = Result<Update>> + Send + 'static,
    ) {
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let ctx = ctx.clone();
        engine.spawn(async move {
            let _ = tx.send(request.await).await;
            ctx.request_repaint();
        });
    }
}

fn catalog_ui(
    ui: &mut Ui,
    title: &str,
    catalog: &ModelCatalog,
    task: Option<ModelTask>,
) -> Option<ModelChoice> {
    let mut selected = None;
    ui.push_id(title, |ui| {
        let mut offered = false;
        for choice in catalog
            .choices
            .iter()
            .filter(|choice| task.is_none_or(|task| task.accepts(choice)))
        {
            offered = true;
            if ui.button(&choice.label).clicked() {
                selected = Some(choice.clone());
            }
        }
        if !offered && task.is_some() {
            ui.weak("No compatible models were advertised for this task.");
        } else if !offered && catalog.incomplete.is_empty() {
            ui.weak("No entries were advertised.");
        }
        if !catalog.incomplete.is_empty() {
            ui.collapsing(
                format!("Incomplete capabilities ({})", catalog.incomplete.len()),
                |ui| {
                    for entry in &catalog.incomplete {
                        ui.strong(&entry.label);
                        ui.label(&entry.reason);
                        if !entry.inputs.is_empty() {
                            ui.weak(format!("Advertised inputs · {}", entry.inputs.join(", ")));
                        }
                        if !entry.outputs.is_empty() {
                            ui.weak(format!("Advertised outputs · {}", entry.outputs.join(", ")));
                        }
                    }
                },
            );
        }
    });
    selected
}
