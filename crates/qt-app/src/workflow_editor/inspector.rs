use egui::{ComboBox, RichText, TextEdit};
use qt_core::workflow::{
    BindingIssue, Count, LinkState, Mismatch, Operation, ParameterConstraint, Prompt, TextBinding,
    ValueSpec,
};

use super::*;

impl Project {
    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
    ) {
        if let Some((old, new)) = self.pending_link.clone() {
            ui.strong("Replace input link?");
            ui.label(format!(
                "{} / {} → {} / {}",
                self.title(&old.from.node),
                old.from.port,
                self.title(&old.to.node),
                old.to.port
            ));
            ui.label(format!(
                "New source · {} / {}",
                self.title(&new.from.node),
                new.from.port
            ));
            ui.horizontal(|ui| {
                if ui.button("Replace link").clicked() {
                    self.pending_link = None;
                    self.connect(new, Some(&old));
                }
                if ui.button("Keep current").clicked() {
                    self.pending_link = None;
                }
            });
            ui.separator();
        }
        if self.selected.is_some() || self.selected_link.is_some() {
            self.new_model = None;
        }
        if let Some(link) = self.selected_link.clone() {
            self.link_details(ui, engine, viewport, &link);
        } else if let Some(id) = self
            .selected
            .clone()
            .filter(|key| self.doc.nodes.contains_key(key))
        {
            self.node_details(ui, engine, viewport, &id);
        } else if self.new_model.is_some() {
            self.new_model_ui(ui, engine);
        } else {
            ui.strong("Workflow");
            let before = self.snapshot();
            ui.text_edit_singleline(&mut self.doc.title);
            self.commit(before);
            ui.label("Select a node or link.");
        }
        self.run_controls(ui, engine);
    }

    fn title<'a>(&'a self, id: &'a str) -> &'a str {
        self.doc
            .nodes
            .get(id)
            .map_or(id, |node| node.title.as_str())
    }

    fn link_details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
        link: &Link,
    ) {
        let index = self.doc.links.iter().position(|edge| edge == link);
        ui.strong(if index.is_some() {
            "Link"
        } else {
            "Proposed link"
        });
        ui.label(format!(
            "{} / {}",
            self.title(&link.from.node),
            link.from.port
        ));
        ui.label(format!(
            "→ {} / {}",
            self.title(&link.to.node),
            link.to.port
        ));
        if let Some(output) = self
            .doc
            .nodes
            .get(&link.from.node)
            .and_then(|node| node.schema.outputs.get(&link.from.port))
        {
            ui.weak(&output.value.kind);
        }
        let issue = index.and_then(|index| match &self.doc.link_states()[index] {
            LinkState::Repair(issue) => Some(issue.clone()),
            _ => None,
        });
        if let Some(issue) = &issue {
            ui.colored_label(ui.visuals().error_fg_color, issue.to_string());
        } else if index.is_none() {
            ui.label("This connection needs an image format conversion.");
        }
        if (index.is_none() || matches!(issue, Some(BindingIssue::Type(Mismatch::Format))))
            && let Some((document, adapter)) = self.png_conversion(link)
            && ui.button("Insert PNG conversion").clicked()
        {
            let before = self.snapshot();
            self.doc = document;
            self.selected = Some(adapter);
            self.selected_link = None;
            self.commit(before);
            return;
        }
        if let Some(value) = self
            .run
            .as_ref()
            .and_then(|run| run.value_for_link(link))
            .cloned()
        {
            self.value_ui(ui, engine, viewport, &value);
        }
        if index.is_some() && ui.button("Disconnect").clicked() {
            let before = self.snapshot();
            self.doc.links.retain(|edge| edge != link);
            self.selected_link = None;
            self.commit(before);
        } else if index.is_none() && ui.button("Cancel link").clicked() {
            self.selected_link = None;
        }
    }

    fn node_details(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
        id: &str,
    ) {
        let before = self.snapshot();
        ui.strong("Properties");
        if ui
            .add(
                TextEdit::singleline(&mut self.doc.nodes.get_mut(id).expect("selected node").title)
                    .hint_text("Node title"),
            )
            .changed()
        {
            self.commit(before.clone());
        }

        let node = self.doc.nodes[id].clone();
        if let Operation::Model {
            connection,
            model,
            operation,
        } = &node.operation
        {
            let mut profile = presets::Profile::current(&node.operation);
            ComboBox::from_id_salt(("workflow-model", id))
                .selected_text(profile.map_or("Saved model", |profile| profile.label()))
                .show_ui(ui, |ui| {
                    for entry in presets::Profile::ALL {
                        ui.selectable_value(&mut profile, Some(entry), entry.label());
                    }
                });
            if connection == "fixture" {
                ui.weak(format!("Fixture · {}", node.schema.revision));
            } else {
                ui.label(format!("{model} · {connection}"));
                ui.weak(operation);
                ui.weak("Saved schema").on_hover_text(&node.schema.revision);
            }
            if let Some(next) = profile
                && Some(next) != presets::Profile::current(&node.operation)
            {
                self.pending_model = Some((
                    id.into(),
                    ModelChoice {
                        label: next.label().into(),
                        operation: next.operation(),
                        schema: next.schema(),
                    },
                ));
            }
            self.current_catalog_ui(ui, id, &node);
            if let Some((target, next)) = self.pending_model.clone()
                && target == id
            {
                match self.doc.preview_operation(id, next.operation, next.schema) {
                    Ok(edit) => {
                        ui.separator();
                        ui.strong(next.label);
                        schema_preview(ui, &edit.document.nodes[id]);
                        for change in &edit.links {
                            if let LinkState::Repair(issue) = &change.after {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    format!(
                                        "{} → {} · {issue}",
                                        change.link.from.port, change.link.to.port
                                    ),
                                );
                            }
                        }
                        let mut applied = false;
                        ui.horizontal(|ui| {
                            if ui.button("Apply model").clicked() {
                                let before = self.snapshot();
                                self.doc = edit.document;
                                self.commit(before);
                                self.pending_model = None;
                                self.notice = Some(("Model updated".into(), false));
                                applied = true;
                            }
                            if ui.button("Cancel change").clicked() {
                                self.pending_model = None;
                            }
                        });
                        if applied {
                            return;
                        }
                    }
                    Err(error) => {
                        self.pending_model = None;
                        self.error(format!("{error:#}"));
                    }
                }
            }
            self.connections_ui(ui, engine, id);
        }
        let before_parameters = self.snapshot();
        if self.edit_parameters(ui, id, &node) {
            self.commit(before_parameters);
        }

        for (port, input) in &node.schema.inputs {
            ui.separator();
            ui.strong(&input.label);
            ui.weak(format!(
                "{} · {}",
                input.value.kind,
                if input.sources.min > 0 {
                    "Required"
                } else {
                    "Optional"
                }
            ));
            if input.value.kind == "text" {
                self.prompt_ui(ui, engine, id, port);
            }
            let endpoint = Endpoint {
                node: id.into(),
                port: port.clone(),
            };
            let links = self
                .doc
                .links
                .iter()
                .filter(|link| link.to == endpoint)
                .cloned()
                .collect::<Vec<_>>();
            for link in links {
                if ui
                    .link(format!(
                        "{} / {}",
                        self.title(&link.from.node),
                        link.from.port
                    ))
                    .clicked()
                {
                    self.selected_link = Some(link);
                }
            }
            if self.linking.is_some()
                && !self.doc.nodes[id].prompts.contains_key(port)
                && ui.button("Link selected output here").clicked()
            {
                self.finish_link(endpoint);
            }
        }
        for (port, output) in &node.schema.outputs {
            ui.separator();
            ui.strong(&output.label);
            ui.weak(&output.value.kind);
            if ui.button("Select output to link").clicked() {
                self.linking = Some(Endpoint {
                    node: id.into(),
                    port: port.clone(),
                });
                self.notice = Some(("Select an input to finish the link".into(), false));
            }
            if let Some(mut value) = self.doc.nodes[id].input_values.get(port).cloned() {
                if let WorkflowValue::Text { text } = &mut value {
                    if ui
                        .add(
                            TextEdit::multiline(text)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        let before = self.snapshot();
                        if let Some(node) = self.doc.nodes.get_mut(id) {
                            node.input_values.insert(port.clone(), value);
                        }
                        self.commit(before);
                    }
                } else {
                    self.value_ui(ui, engine, viewport, &value);
                }
            } else if let Some(value) = self
                .run
                .as_ref()
                .and_then(|run| run.nodes.get(id))
                .and_then(|run| run.outputs.get(port))
                .filter(|value| output.value.accepts(&value.spec()).is_ok())
                .cloned()
            {
                self.value_ui(ui, engine, viewport, &value);
            }
        }
        let states = self.doc.link_states();
        for (link, state) in self.doc.links.iter().zip(states) {
            if (link.to.node == id || link.from.node == id)
                && let LinkState::Repair(issue) = state
                && ui
                    .link(
                        RichText::new(format!(
                            "Repair {} → {} · {issue}",
                            link.from.port, link.to.port
                        ))
                        .color(ui.visuals().error_fg_color),
                    )
                    .clicked()
            {
                self.selected_link = Some(link.clone());
            }
        }
        if let Some(run) = &self.run
            && let Some(record) = run.nodes.get(id).cloned()
        {
            ui.separator();
            if let Some(saved) = run.document.nodes.get(id) {
                ui.collapsing("Recorded operation", |ui| {
                    match &saved.operation {
                        Operation::Model {
                            connection,
                            model,
                            operation,
                        } => {
                            ui.label(format!("{model} · {connection}"));
                            ui.weak(operation);
                        }
                        Operation::Adapter { adapter, operation } => {
                            ui.label(format!("{adapter} · {operation}"));
                        }
                        _ => {}
                    }
                    ui.weak(&saved.schema.revision);
                    if let Some(job_id) = &record.job_id
                        && ui
                            .small_button("Copy job ID")
                            .on_hover_text(job_id)
                            .clicked()
                    {
                        ui.ctx().copy_text(job_id.clone());
                    }
                    let mut saved = saved.clone();
                    saved.parameters.clone_from(&record.parameters);
                    schema_preview(ui, &saved);
                });
            }
            if !record.inputs.is_empty() {
                ui.collapsing("Recorded inputs", |ui| {
                    for (port, values) in &record.inputs {
                        for (index, value) in values.iter().enumerate() {
                            ui.push_id((port, index), |ui| {
                                ui.strong(port);
                                self.value_ui(ui, engine, viewport, value);
                            });
                        }
                    }
                });
            }
            for (port, value) in &record.outputs {
                if node.schema.outputs.get(port).is_none_or(|output| {
                    output.value.accepts(&value.spec()).is_err()
                        || node
                            .input_values
                            .get(port)
                            .is_some_and(|current| current != value)
                }) {
                    ui.push_id(("historical-output", port), |ui| {
                        ui.strong(format!("Recorded output · {port}"));
                        self.value_ui(ui, engine, viewport, value);
                    });
                }
            }
            if let Some(error) = &record.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        }
    }

    fn edit_parameters(&mut self, ui: &mut Ui, id: &str, node: &Node) -> bool {
        let mut changed = false;
        for (key, spec) in &node.schema.parameters {
            ui.label(&spec.label);
            let mut value = node.parameters.get(key).unwrap_or(&spec.default).clone();
            let next = match &spec.constraint {
                ParameterConstraint::Text => {
                    let mut text = value.as_str().unwrap_or_default().to_owned();
                    ui.text_edit_singleline(&mut text)
                        .changed()
                        .then(|| text.into())
                }
                ParameterConstraint::Toggle => {
                    let mut on = value.as_bool().unwrap_or_default();
                    ui.checkbox(&mut on, &spec.label)
                        .changed()
                        .then(|| on.into())
                }
                ParameterConstraint::Choice { values } => {
                    ComboBox::from_id_salt((id, key))
                        .selected_text(value.as_str().unwrap_or_default())
                        .show_ui(ui, |ui| {
                            for choice in values {
                                ui.selectable_value(&mut value, choice.clone().into(), choice);
                            }
                        });
                    Some(value)
                }
                ParameterConstraint::Number { min, max, integer } => {
                    let mut number = value.as_f64().unwrap_or(*min);
                    ui.add(
                        egui::DragValue::new(&mut number)
                            .range(*min..=*max)
                            .max_decimals(if *integer { 0 } else { 4 }),
                    )
                    .changed()
                    .then(|| {
                        if *integer {
                            number.round().into()
                        } else {
                            number.into()
                        }
                    })
                }
            };
            if let Some(next) = next
                && &next != node.parameters.get(key).unwrap_or(&spec.default)
                && spec.accepts(&next)
                && let Some(node) = self.doc.nodes.get_mut(id)
            {
                changed = true;
                node.parameters.insert(key.clone(), next);
            }
        }
        changed
    }

    fn prompt_ui(&mut self, ui: &mut Ui, engine: &Engine, id: &str, port: &str) {
        let before = self.snapshot();
        let mut prompt = self.doc.nodes[id].prompts.get(port).cloned();
        let mut mode = match &prompt {
            None => 0,
            Some(Prompt::Literal { .. }) => 1,
            Some(Prompt::Template { .. }) => 2,
        };
        let prior = mode;
        ComboBox::from_id_salt(("prompt-source", id, port))
            .selected_text(["Linked", "Literal", "Template"][mode])
            .show_ui(ui, |ui| {
                for (index, name) in ["Linked", "Literal", "Template"].into_iter().enumerate() {
                    ui.selectable_value(&mut mode, index, name);
                }
            });
        if mode != prior {
            prompt = match mode {
                1 => Some(Prompt::Literal {
                    text: String::new(),
                }),
                2 => Some(Prompt::Template {
                    template: "prompt".into(),
                    revision: "1".into(),
                    body: String::new(),
                    tokens: BTreeMap::new(),
                }),
                _ => None,
            };
        }
        if let Some(Prompt::Template {
            template,
            revision,
            body,
            tokens,
        }) = &prompt
        {
            let mut choice = None;
            let selected = self
                .templates
                .iter()
                .find(|saved| {
                    saved.id == *template && saved.revision == *revision && saved.body == *body
                })
                .map_or_else(
                    || "Choose saved template".into(),
                    |saved| format!("{} · {}", saved.id, saved.revision),
                );
            ComboBox::from_id_salt(("saved-prompt", id, port))
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    if self.templates.is_empty() {
                        ui.weak("No saved templates in this project");
                    }
                    for saved in &self.templates {
                        if ui
                            .selectable_label(
                                saved.id == *template && saved.revision == *revision,
                                format!("{} · {}", saved.id, saved.revision),
                            )
                            .clicked()
                        {
                            choice = Some(saved);
                        }
                    }
                });
            if let Some(saved) = choice {
                match saved.bind(tokens) {
                    Ok(bound) => prompt = Some(bound),
                    Err(error) => self.error(error.to_string()),
                }
            }
        }
        match &mut prompt {
            Some(Prompt::Literal { text }) => {
                ui.add(
                    TextEdit::multiline(text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
            }
            Some(Prompt::Template {
                template,
                revision,
                body,
                tokens,
            }) => {
                let idle = self.pending.is_none() && self.running.is_none();
                ui.label("Template ID");
                ui.text_edit_singleline(template);
                ui.label("Revision");
                ui.text_edit_singleline(revision);
                let saved = self.templates.iter().any(|saved| {
                    saved.id == *template && saved.revision == *revision && saved.body == *body
                });
                ui.add_enabled(
                    !saved,
                    TextEdit::multiline(body)
                        .hint_text("{{subject}}")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                if saved {
                    ui.weak("Enter a new revision to edit the saved body.");
                }
                let draft = SavedPromptTemplate {
                    id: template.clone(),
                    revision: revision.clone(),
                    body: body.clone(),
                };
                ui.horizontal(|ui| {
                    if let Some(store) = self.store.clone() {
                        if ui
                            .add_enabled(
                                idle && !saved,
                                egui::Button::new("Save template revision"),
                            )
                            .clicked()
                        {
                            let draft = draft.clone();
                            let store = store.clone();
                            self.background(ui.ctx(), engine, move || {
                                store
                                    .save_prompt_template(draft)
                                    .map(|templates| Update::Templates(templates, true))
                            });
                        }
                        if ui
                            .add_enabled(
                                idle && self.pending.is_none(),
                                egui::Button::new("Refresh templates"),
                            )
                            .clicked()
                        {
                            self.background(ui.ctx(), engine, move || {
                                store
                                    .prompt_templates()
                                    .map(|templates| Update::Templates(templates, false))
                            });
                        }
                    }
                });
                let candidates = self
                    .doc
                    .nodes
                    .iter()
                    .filter(|(node, _)| node.as_str() != id)
                    .flat_map(|(node, spec)| {
                        spec.schema
                            .outputs
                            .iter()
                            .filter(|(_, output)| output.value.kind == "text")
                            .map(move |(port, _)| Endpoint {
                                node: node.clone(),
                                port: port.clone(),
                            })
                    })
                    .collect::<Vec<_>>();
                for name in draft.placeholders().unwrap_or_default() {
                    let token = name.to_owned();
                    ui.label(&token);
                    let mut binding = tokens.get(&token).cloned();
                    let text = match &binding {
                        None => "Choose a binding".into(),
                        Some(TextBinding::Literal { .. }) => "Literal".into(),
                        Some(TextBinding::Output { endpoint }) => {
                            format!("{} / {}", self.title(&endpoint.node), endpoint.port)
                        }
                    };
                    ComboBox::from_id_salt((id, port, &token))
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            if ui.button("Literal").clicked() {
                                binding = Some(TextBinding::Literal {
                                    text: String::new(),
                                });
                                ui.close();
                            }
                            for endpoint in &candidates {
                                if ui
                                    .button(format!(
                                        "{} / {}",
                                        self.title(&endpoint.node),
                                        endpoint.port
                                    ))
                                    .clicked()
                                {
                                    binding = Some(TextBinding::Output {
                                        endpoint: endpoint.clone(),
                                    });
                                    ui.close();
                                }
                            }
                        });
                    if let Some(TextBinding::Literal { text }) = &mut binding {
                        ui.text_edit_singleline(text);
                    }
                    if let Some(binding) = binding {
                        tokens.insert(token, binding);
                    }
                }
            }
            None => {}
        }
        if let Some(ref template @ Prompt::Template { .. }) = prompt {
            let preview = template.resolve(|endpoint| {
                match self
                    .doc
                    .nodes
                    .get(&endpoint.node)?
                    .input_values
                    .get(&endpoint.port)
                    .or_else(|| {
                        self.run
                            .as_ref()?
                            .nodes
                            .get(&endpoint.node)?
                            .outputs
                            .get(&endpoint.port)
                    })? {
                    WorkflowValue::Text { text } => Some(text.clone()),
                    _ => None,
                }
            });
            ui.weak(preview.unwrap_or_else(|error| error.to_string()));
        }
        if let Some(node) = self.doc.nodes.get_mut(id) {
            if let Some(prompt) = prompt {
                node.prompts.insert(port.into(), prompt);
            } else {
                node.prompts.remove(port);
            }
        }
        self.commit(before);
    }

    fn run_controls(&mut self, ui: &mut Ui, engine: &Engine) {
        if self.history.is_empty() {
            return;
        }
        ui.separator();
        ui.strong("Runs");
        let mut selected = None;
        ComboBox::from_id_salt("workflow-runs")
            .selected_text(
                self.run
                    .as_ref()
                    .map_or("Select attempt", |run| status_label(&run.status)),
            )
            .show_ui(ui, |ui| {
                for id in &self.history {
                    if ui.button(id).clicked() {
                        selected = Some(id.clone());
                        ui.close();
                    }
                }
            });
        if let (Some(run), Some(store)) = (selected, self.store.clone()) {
            let id = self.id.clone();
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx);
            let ctx = ui.ctx().clone();
            engine.spawn(async move {
                let result = store.load_run(&id, &run).await.map(Update::Attempt);
                let _ = tx.send(result).await;
                ctx.request_repaint();
            });
        }
        if let Some(run) = &self.run
            && ui
                .small_button("Copy attempt ID")
                .on_hover_text(&run.id)
                .clicked()
        {
            ui.ctx().copy_text(run.id.clone());
        }
        if let Some(run) = &self.run
            && matches!(run.status, RunStatus::Failed | RunStatus::Cancelled)
            && ui.button("Retry attempt").clicked()
        {
            self.start(ui.ctx(), engine, None, Some(run.id.clone()));
        }
    }

    fn value_ui(
        &mut self,
        ui: &mut Ui,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
        value: &WorkflowValue,
    ) {
        match value {
            WorkflowValue::Text { text } => {
                ui.label(text);
            }
            WorkflowValue::Artifact {
                asset,
                kind,
                format,
                metadata,
                ..
            } => {
                ui.label(format!(
                    "{kind} · {format} · {}",
                    qt_core::util::human_bytes(asset.len() as usize)
                ));
                ui.weak(asset.hash());
                if !metadata.is_empty() {
                    for (name, value) in metadata {
                        ui.label(format!("{name} · {value}"));
                    }
                }
                self.artifact_preview(ui, engine, viewport, value);
            }
        }
    }
}

fn count_label(count: Count, unit: &str) -> String {
    match count.max {
        Some(1) if count.min == 1 => format!("1 {unit}"),
        Some(max) if count.min == max => format!("{max} {unit}s"),
        Some(max) => format!("{}–{max} {unit}s", count.min),
        None => format!("{} or more {unit}s", count.min),
    }
}

fn value_spec_ui(ui: &mut Ui, spec: &ValueSpec) {
    let details = std::iter::once(spec.kind.clone())
        .chain(spec.formats.iter().cloned())
        .chain(spec.items.map(|items| count_label(items, "item")))
        .chain((!spec.metadata.is_empty()).then(|| {
            format!(
                "Metadata · {}",
                spec.metadata.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        }))
        .collect::<Vec<_>>();
    ui.weak(details.join(" · "));
}

pub(super) fn schema_preview(ui: &mut Ui, node: &Node) {
    let schema = &node.schema;
    let inputs = schema
        .inputs
        .values()
        .map(|port| port.label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let outputs = schema
        .outputs
        .values()
        .map(|port| port.label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    ui.label(format!("Inputs · {inputs}"));
    ui.label(format!("Outputs · {outputs}"));
    ui.collapsing("Ports and settings", |ui| {
        for input in schema.inputs.values() {
            ui.label(format!(
                "Input · {} · {}",
                input.label,
                count_label(input.sources, "source")
            ));
            value_spec_ui(ui, &input.value);
        }
        for output in schema.outputs.values() {
            ui.label(format!("Output · {}", output.label));
            value_spec_ui(ui, &output.value);
        }
        for (key, parameter) in &schema.parameters {
            let value = node.parameters.get(key).unwrap_or(&parameter.default);
            ui.label(format!("{} · {value}", parameter.label));
        }
    });
}
