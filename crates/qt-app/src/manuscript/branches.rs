//! Inspector controls for the optional interactive story graph.
//!
//! Scene order belongs to `Book`; this panel only edits stable-id routes.

mod map;
mod storylet;

use super::{ActionKind, Files, UiBinding, editorial_job};
use anyhow::{Context, Result, ensure};
use qt_novel::{Book, BranchDiagnostic, Choice, ChoiceRules, StoryStructure, StructureSnapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

enum Request {
    Load,
    Inspect(BranchDiagnostic),
    Restore(History),
    SetEntry(String),
    ToggleEnding(String),
    SetDiscoveries {
        scene: String,
        flags: BTreeSet<String>,
    },
    Inventory {
        flag: String,
        name: Option<String>,
    },
    Storylet(Box<qt_novel::Storylet>),
    Add(Box<Add>),
    Remove {
        source: String,
        label: String,
    },
    Edit(Box<Edit>),
}

struct Edit {
    source: String,
    expected: Choice,
    label: String,
    target: String,
    requires: BTreeSet<String>,
    rules: ChoiceRules,
}

struct Add {
    source: String,
    label: String,
    target: String,
    requires: BTreeSet<String>,
    rules: ChoiceRules,
}

#[derive(Debug, Clone)]
struct History {
    target: Option<Arc<StructureSnapshot>>,
    redo: bool,
}

#[derive(Debug, Default)]
struct Output {
    graph: Option<Arc<StructureSnapshot>>,
    manuscript: Option<Book>,
    history: Option<History>,
    unchanged: bool,
    evidence: Option<(BranchDiagnostic, String, String)>,
    declared: Vec<String>,
    cards: BTreeMap<String, Vec<String>>,
    reports: BTreeMap<String, Vec<BranchDiagnostic>>,
}

impl Output {
    fn analyze(graph: Option<StructureSnapshot>, book: &Book) -> Self {
        let mut output = Self {
            manuscript: Some(book.clone()),
            ..Self::default()
        };
        if let Some(graph) = graph {
            for issue in graph.diagnostic_items(book) {
                let scene = issue.scene.clone().unwrap_or_default();
                output
                    .cards
                    .entry(scene.clone())
                    .or_default()
                    .push(issue.card_text.clone());
                output.reports.entry(scene).or_default().push(issue);
            }
            output.declared = graph.declared_discoveries().into_iter().collect();
            output.graph = Some(Arc::new(graph));
        }
        output
    }
}

fn valid_scene(book: &Book, id: &str, kind: &str) -> Result<()> {
    ensure!(
        book.scenes.iter().any(|scene| scene.id == id),
        "Choose an existing {kind} scene."
    );
    Ok(())
}

fn execute(
    root: &Path,
    book: &Book,
    expected: Option<&StructureSnapshot>,
    request: Request,
) -> Result<Output> {
    let current = StoryStructure::snapshot(root)?;
    if matches!(request, Request::Load) {
        return Ok(Output::analyze(current, book));
    }
    ensure!(
        current.as_ref() == expected,
        "Story graph changed. Reload branches before continuing."
    );
    if let Request::Restore(history) = request {
        if let Some(previous) = history.target {
            previous.restore(root)?;
        } else {
            StoryStructure::default().save(root)?;
        }
        let mut output = Output::analyze(StoryStructure::snapshot(root)?, book);
        output.history = Some(History {
            target: current.map(Arc::new),
            redo: !history.redo,
        });
        return Ok(output);
    }
    let mut graph = current.as_deref().cloned().unwrap_or_default();
    match request {
        Request::Load => unreachable!(),
        Request::Inspect(issue) => {
            let mut output = Output::analyze(current, book);
            ensure!(
                output.reports.values().flatten().any(|row| row == &issue),
                "Diagnostic changed. Reload branches before continuing."
            );
            let (pointer, value) = output
                .graph
                .as_ref()
                .context("Missing branch graph")?
                .evidence(&issue)?;
            let detail = if pointer.is_empty() {
                "This finding concerns the whole graph.".to_owned()
            } else {
                match value.as_ref() {
                    None => "No value is set here.".to_owned(),
                    Some(value) => {
                        let text = serde_json::to_string_pretty(value)?;
                        let mut preview = text.chars().take(1200).collect::<String>();
                        if preview.len() < text.len() {
                            preview.push('…');
                        }
                        preview
                    }
                }
            };
            output.evidence = Some((issue, pointer, detail));
            return Ok(output);
        }
        Request::Restore(_) => unreachable!(),
        Request::SetEntry(scene) => {
            valid_scene(book, &scene, "entry")?;
            graph.set_entry(scene);
        }
        Request::ToggleEnding(scene) => {
            valid_scene(book, &scene, "ending")?;
            graph.toggle_ending(scene)?;
        }
        Request::SetDiscoveries { scene, flags } => {
            valid_scene(book, &scene, "discovery")?;
            if flags.is_empty() {
                graph.discoveries.remove(&scene);
            } else {
                graph.discoveries.insert(scene, flags);
            }
        }
        Request::Inventory { flag, name } => {
            if let Some(name) = name {
                graph.inventory_items.insert(flag, name);
            } else {
                graph.inventory_items.remove(&flag);
            }
        }
        Request::Storylet(offer) => graph.offer_storylet(book, &offer)?,
        Request::Add(add) => {
            let Add {
                source,
                label,
                target,
                requires,
                rules,
            } = *add;
            valid_scene(book, &source, "source")?;
            valid_scene(book, &target, "target")?;
            graph.add_choice(&source, &label, target)?;
            let choice = graph
                .choices
                .get_mut(&source)
                .and_then(|choices| {
                    choices
                        .iter_mut()
                        .find(|choice| choice.label == label.trim())
                })
                .context("Added choice disappeared; reload branches before continuing.")?;
            choice.requires = requires;
            choice.rules = rules;
        }
        Request::Remove { source, label } => {
            graph.remove_choice(&source, &label)?;
        }
        Request::Edit(edit) => {
            let Edit {
                source,
                expected,
                label,
                target,
                requires,
                rules,
            } = *edit;
            valid_scene(book, &source, "source")?;
            valid_scene(book, &target, "target")?;
            graph.edit_choice(&source, &expected, &label, &target)?;
            // The API compares the complete old choice and changes only visible fields,
            // retaining unknown fields and its position. Update the public rules after it.
            let choice = graph
                .choices
                .get_mut(&source)
                .and_then(|choices| {
                    choices
                        .iter_mut()
                        .find(|choice| choice.label == label.trim())
                })
                .context("Edited choice disappeared; reload branches before continuing.")?;
            choice.requires = requires;
            choice.rules = rules;
        }
    }
    if current.as_deref() == Some(&graph) || current.is_none() && graph.is_empty() {
        let mut output = Output::analyze(current, book);
        output.unchanged = true;
        return Ok(output);
    }
    graph.save(root)?;
    let mut output = Output::analyze(StoryStructure::snapshot(root)?, book);
    if expected != output.graph.as_deref() {
        output.history = Some(History {
            target: current.map(Arc::new),
            redo: false,
        });
    }
    Ok(output)
}

fn flags(text: &str) -> BTreeSet<String> {
    text.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}
fn flag_text(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(", ")
}

#[derive(Default)]
struct ChoiceForm {
    source: String,
    label: String,
    target: String,
    requires: String,
    forbids: String,
    grant: String,
    remove: String,
    needs: String,
    sets: String,
    counter: Option<qt_novel::CounterRule>,
}

impl ChoiceForm {
    fn existing(source: String, choice: &Choice) -> Self {
        Self {
            source,
            label: choice.label.clone(),
            target: choice.to.clone(),
            requires: flag_text(&choice.requires),
            forbids: flag_text(&choice.rules.forbids),
            grant: flag_text(&choice.rules.grant),
            remove: flag_text(&choice.rules.remove),
            needs: ChoiceRules::pairs(&choice.rules.requires_relationships),
            sets: ChoiceRules::pairs(&choice.rules.relationships),
            counter: choice.rules.counter.clone(),
        }
    }
    fn rules(&self) -> Result<ChoiceRules> {
        Ok(ChoiceRules {
            forbids: flags(&self.forbids),
            grant: flags(&self.grant),
            remove: flags(&self.remove),
            requires_relationships: ChoiceRules::parse_relationships(&self.needs)?,
            relationships: ChoiceRules::parse_relationships(&self.sets)?,
            counter: self.counter.clone(),
        })
    }
    fn counter_fields(&mut self, ui: &mut egui::Ui) {
        let Some(rule) = &mut self.counter else {
            if ui.button("Add counter").clicked() {
                self.counter = Some(qt_novel::CounterRule {
                    id: String::new(),
                    min: 0,
                    max: 9999,
                    add: Some(1),
                    set: None,
                });
            }
            return;
        };
        ui.strong("Story counter");
        ui.weak("Starts at zero. Use the same name across choices. Counter rules are public in reader exports.");
        ui.add(egui::TextEdit::singleline(&mut rule.id).hint_text("Counter name"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Offer from");
            ui.add(egui::DragValue::new(&mut rule.min).range(0..=9999));
            ui.label("through");
            ui.add(egui::DragValue::new(&mut rule.max).range(0..=9999));
        });
        ui.horizontal_wrapped(|ui| {
            for (label, add, set) in [
                ("Check only", None, None),
                ("Add", Some(1), None),
                ("Set", None, Some(0)),
            ] {
                let selected =
                    rule.add.is_some() == add.is_some() && rule.set.is_some() == set.is_some();
                if ui.selectable_label(selected, label).clicked() && !selected {
                    rule.add = add;
                    rule.set = set;
                }
            }
            if let Some(delta) = &mut rule.add {
                ui.add(egui::DragValue::new(delta).range(-9999..=9999));
            }
            if let Some(target) = &mut rule.set {
                ui.add(egui::DragValue::new(target).range(0..=9999));
            }
        });
        ui.weak("Add a negative number to spend. Choices that would leave 0–9999 are hidden.");
        if ui.small_button("Remove counter rule").clicked() {
            self.counter = None;
        }
    }

    fn fields(&mut self, ui: &mut egui::Ui, book: &Book, source_fixed: bool) {
        scene_picker(
            ui,
            "From scene",
            "choice-source",
            book,
            &mut self.source,
            source_fixed,
        );
        ui.label("Choice label");
        ui.text_edit_singleline(&mut self.label);
        scene_picker(
            ui,
            "To scene",
            "choice-target",
            book,
            &mut self.target,
            false,
        );
        ui.collapsing("Availability and consequences", |ui| {
            ui.label("Requires discoveries (comma separated)");
            ui.text_edit_singleline(&mut self.requires);
            ui.label("Forbids discoveries (comma separated)");
            ui.text_edit_singleline(&mut self.forbids);
            ui.label("Grant discoveries (comma separated)");
            ui.text_edit_singleline(&mut self.grant);
            ui.label("Remove discoveries (comma separated)");
            ui.text_edit_singleline(&mut self.remove);
            ui.label("Requires relationships (from>to=state)");
            ui.text_edit_singleline(&mut self.needs);
            ui.label("Set relationships (from>to=state; blank state clears)");
            ui.text_edit_singleline(&mut self.sets);
            self.counter_fields(ui);
        });
    }
}

#[derive(Default)]
pub(super) struct Branches {
    map_open: bool,
    reveal_edit: bool,
    loaded: bool,
    snapshot: Output,
    pending: Option<async_channel::Receiver<Result<Output>>>,
    notice: String,
    failed: bool,
    discoveries: String,
    discoveries_scene: Option<String>,
    item: Option<(String, String)>,
    add: ChoiceForm,
    storylet: storylet::Form,
    edit: Option<(Choice, ChoiceForm)>,
    remove: Option<(String, String)>,
}

impl Branches {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: &Book,
        scene: Option<&str>,
    ) {
        let mut reveal_failure = false;
        let mut reveal_evidence = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.disable();
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.pending = None;
                    self.notice = "Branch worker stopped.".into();
                    reveal_failure = true;
                }
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok(mut output) => {
                            if output.unchanged {
                                self.notice = "No branch changes.".into();
                            } else if output.evidence.is_some() {
                                reveal_evidence = true;
                                output.history = self.snapshot.history.take();
                                self.snapshot = output;
                                self.notice = "Checked saved branch evidence.".into();
                            } else {
                                self.loaded = true;
                                self.snapshot = output;
                                self.edit = None;
                                self.remove = None;
                                self.discoveries_scene = None;
                                self.item = None;
                                self.storylet = Default::default();
                                self.notice = "Branches updated.".into();
                            }
                        }
                        Err(error) => {
                            self.notice = format!("{error:#}");
                            reveal_failure = true;
                        }
                    }
                }
            }
        }
        if !self.notice.is_empty() {
            self.failed |= reveal_failure;
            let notice = if self.failed {
                ui.colored_label(ui.visuals().warn_fg_color, &self.notice)
            } else {
                ui.small(&self.notice)
            };
            if reveal_failure {
                notice.scroll_to_me(Some(egui::Align::Min));
            }
        }
        if !self.loaded {
            if ui.button("Load branches").clicked() {
                self.submit(engine, binding, files, book, Request::Load);
            }
            ui.weak("Load the optional story graph before creating or editing branches.");
            return;
        }
        if self.snapshot.manuscript.as_ref() != Some(book) {
            ui.weak("Manuscript changed. Reload branches to check the new routes.");
            self.map_open = false;
            if ui.button("Reload branches").clicked() {
                self.submit(engine, binding, files, book, Request::Load);
            }
            return;
        }
        if let Some(history) = &self.snapshot.history
            && ui
                .button(if history.redo {
                    "Redo branch edit"
                } else {
                    "Undo branch edit"
                })
                .clicked()
        {
            self.submit(
                engine,
                binding,
                files,
                book,
                Request::Restore(history.clone()),
            );
        }
        if self.snapshot.graph.is_none() {
            if ui.button("Reload branches").clicked() {
                self.submit(engine, binding, files, book, Request::Load);
            }
            if let Some(scene) = scene
                && ui.button("Start branching from this scene").clicked()
            {
                self.submit(
                    engine,
                    binding,
                    files,
                    book,
                    Request::SetEntry(scene.into()),
                );
            }
            ui.weak("This remains a linear manuscript until you explicitly start branching.");
            return;
        }
        let graph = self.snapshot.graph.clone().expect("checked above");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reload branches").clicked() {
                self.submit(engine, binding, files, book, Request::Load);
            }
            if ui.small_button("Open structure JSON").clicked() {
                files.open_source("story/structure.json".into());
            }
        });

        if let Some(scene) = scene {
            self.scene_controls(ui, (engine, binding), files, book, &graph, scene);
        } else {
            ui.weak("Open a scene to set its entry, ending, discoveries, or choices.");
        }
        ui.separator();
        if self.edit.is_none() && ui.button("Open branch map").clicked() {
            self.map_open = true;
        }
        // A floating window does not inherit the parent panel's disabled state.
        // Don't let it replace an in-progress edit or act on a pending reload.
        if self.pending.is_some() || self.edit.is_some() || !ui.is_enabled() {
            self.map_open = false;
        }
        if self.map_open
            && let Some(action) = map::show(
                ui.ctx(),
                &mut self.map_open,
                book,
                &graph,
                scene,
                &self.snapshot.cards,
            )
        {
            self.map_open = false;
            match action {
                map::Action::Open(index) => open_scene(files, book, &book.scenes[index].id),
                map::Action::Edit(index, row) => {
                    let source = &book.scenes[index].id;
                    let choice = &graph.choices[source][row];
                    self.edit =
                        Some((choice.clone(), ChoiceForm::existing(source.clone(), choice)));
                    self.reveal_edit = true;
                    self.remove = None;
                }
            }
        }
        if self.edit.is_none()
            && let Some(change) = self.inventory(ui, &graph)
        {
            self.submit(engine, binding, files, book, change);
        }
        if self.edit.is_none()
            && let Some(offer) = self.storylet.ui(ui, book, &graph, &self.snapshot.declared)
        {
            self.submit(
                engine,
                binding,
                files,
                book,
                Request::Storylet(Box::new(offer)),
            );
        }
        self.routes(ui, engine, binding, files, book, &graph);
        ui.separator();
        ui.strong("Diagnostics");
        if self.snapshot.reports.is_empty() {
            ui.weak("No route diagnostics. Cycles are allowed.");
        }
        let mut inspect = None;
        for (id, messages) in &self.snapshot.reports {
            if !id.is_empty() {
                ui.strong(scene_label(book, id));
            }
            for message in messages {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&message.text);
                    if ui.small_button("Show evidence").clicked() {
                        inspect = Some(message.clone());
                    }
                    if !id.is_empty() && ui.small_button("Open scene").clicked() {
                        open_scene(files, book, id);
                    }
                });
                if let Some((issue, pointer, detail)) = &self.snapshot.evidence
                    && issue == message
                {
                    let evidence = ui.group(|ui| {
                        ui.strong("Checked branch snapshot");
                        ui.monospace("story/structure.json");
                        if !pointer.is_empty() {
                            ui.monospace(pointer);
                        }
                        ui.add(egui::Label::new(egui::RichText::new(detail).monospace()).wrap());
                    });
                    if reveal_evidence {
                        evidence.response.scroll_to_me(Some(egui::Align::Center));
                    }
                }
            }
        }
        if let Some(issue) = inspect {
            self.submit(engine, binding, files, book, Request::Inspect(issue));
        }
    }

    fn inventory(&mut self, ui: &mut egui::Ui, graph: &StoryStructure) -> Option<Request> {
        let mut change = None;
        ui.collapsing("Reader inventory", |ui| {
            ui.weak("Readers carry the item until a choice removes its discovery.");
            if self.snapshot.declared.is_empty() {
                ui.label("Add a discovery to a scene or grant one on a choice first.");
                return;
            }
            let mut selected = None;
            egui::ComboBox::from_id_salt("item-discovery")
                .selected_text(self.item.as_ref().map_or("Choose discovery", |(id, _)| id))
                .width(ui.available_width().min(220.))
                .show_ui(ui, |ui| {
                    let height = ui.spacing().interact_size.y;
                    egui::ScrollArea::vertical().max_height(180.).show_rows(
                        ui,
                        height,
                        self.snapshot.declared.len(),
                        |ui, range| {
                            for flag in &self.snapshot.declared[range] {
                                let current = self.item.as_ref().is_some_and(|(id, _)| id == flag);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), height],
                                        egui::Button::selectable(current, flag).truncate(),
                                    )
                                    .clicked()
                                {
                                    selected = Some(flag.clone());
                                }
                            }
                        },
                    );
                });
            if let Some(flag) = selected {
                let name = graph
                    .inventory_items
                    .get(&flag)
                    .cloned()
                    .unwrap_or_default();
                self.item = Some((flag, name));
            }
            if let Some((flag, name)) = &mut self.item {
                ui.label("Item name");
                ui.add(
                    egui::TextEdit::singleline(name)
                        .char_limit(80)
                        .hint_text("Brass key"),
                );
                ui.weak("Published names are visible in exported story data.");
                if ui
                    .add_enabled(!name.trim().is_empty(), egui::Button::new("Save item"))
                    .clicked()
                {
                    change = Some(Request::Inventory {
                        flag: flag.clone(),
                        name: Some(name.trim().into()),
                    });
                }
            }
            for (flag, name) in &graph.inventory_items {
                ui.horizontal_wrapped(|ui| {
                    if ui.link(name).clicked() {
                        self.item = Some((flag.clone(), name.clone()));
                    }
                    ui.weak(flag);
                    if ui
                        .small_button("Remove item")
                        .on_hover_text("Keep the discovery and all choice rules")
                        .clicked()
                    {
                        change = Some(Request::Inventory {
                            flag: flag.clone(),
                            name: None,
                        });
                    }
                });
            }
        });
        change
    }
    fn scene_controls(
        &mut self,
        ui: &mut egui::Ui,
        authorization: (&qt_core::Engine, &Option<UiBinding>),
        files: &mut Files,
        book: &Book,
        graph: &StoryStructure,
        scene: &str,
    ) {
        let (engine, binding) = authorization;
        ui.strong(format!("Scene · {scene}"));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    graph.entry.as_deref() != Some(scene),
                    egui::Button::new("Set as entry"),
                )
                .clicked()
            {
                self.submit(
                    engine,
                    binding,
                    files,
                    book,
                    Request::SetEntry(scene.into()),
                );
            }
            if ui
                .button(if graph.endings.contains(scene) {
                    "Unmark ending"
                } else {
                    "Mark ending"
                })
                .clicked()
            {
                self.submit(
                    engine,
                    binding,
                    files,
                    book,
                    Request::ToggleEnding(scene.into()),
                );
            }
        });
        if self.discoveries_scene.as_deref() != Some(scene) {
            self.discoveries = graph
                .discoveries
                .get(scene)
                .map(flag_text)
                .unwrap_or_default();
            self.discoveries_scene = Some(scene.into());
        }
        ui.label("Discoveries on visiting this scene (comma separated)");
        ui.text_edit_singleline(&mut self.discoveries);
        if ui.small_button("Save discoveries").clicked() {
            self.submit(
                engine,
                binding,
                files,
                book,
                Request::SetDiscoveries {
                    scene: scene.into(),
                    flags: flags(&self.discoveries),
                },
            );
        }
    }

    fn routes(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: &Book,
        graph: &StoryStructure,
    ) {
        ui.strong("Story map");
        if let Some((expected, form)) = &mut self.edit {
            let title = ui.label("Edit choice");
            if std::mem::take(&mut self.reveal_edit) {
                title.scroll_to_me(Some(egui::Align::Min));
            }
            form.fields(ui, book, true);
            let mut request = None;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save choice").clicked() {
                    match form.rules() {
                        Ok(rules) => {
                            request = Some(Request::Edit(Box::new(Edit {
                                source: form.source.trim().into(),
                                expected: expected.clone(),
                                label: form.label.clone(),
                                target: form.target.trim().into(),
                                requires: flags(&form.requires),
                                rules,
                            })))
                        }
                        Err(error) => self.notice = format!("{error:#}"),
                    }
                }
                if ui.small_button("Cancel").clicked() {
                    cancel = true;
                }
            });
            if cancel {
                self.edit = None;
            }
            if let Some(request) = request {
                self.submit(engine, binding, files, book, request);
            }
            return;
        }
        // Keep manuscript order stable, including scenes without outgoing choices.
        // The graph can contain cycles, so a flat adjacency map also makes every
        // destination reachable without recursively expanding the same scene.
        if graph.entry.is_none() {
            ui.weak("No entry scene set.");
        }
        let mut sources: Vec<&str> = book.scenes.iter().map(|s| s.id.as_str()).collect();
        for source in graph
            .choices
            .keys()
            .chain(graph.endings.iter())
            .chain(graph.entry.iter())
        {
            if !sources.contains(&source.as_str()) {
                sources.push(source.as_str());
            }
        }
        for source in sources {
            let mut heading = scene_label(book, source);
            if graph.entry.as_deref() == Some(source) {
                heading.push_str(" · Start");
            }
            if graph.endings.contains(source) {
                heading.push_str(" · Ending");
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(heading);
                if ui
                    .add_enabled(
                        book.scenes.iter().any(|s| s.id == source),
                        egui::Button::new("Open scene").small(),
                    )
                    .clicked()
                {
                    open_scene(files, book, source);
                }
            });
            let Some(choices) = graph.choices.get(source) else {
                ui.weak("No outgoing choices");
                continue;
            };
            for choice in choices {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} → {}",
                        choice.label,
                        scene_label(book, &choice.to)
                    ));
                    if choice.conditional()
                        || !choice.rules.grant.is_empty()
                        || !choice.rules.remove.is_empty()
                        || !choice.rules.relationships.is_empty()
                        || choice.rules.counter.is_some()
                    {
                        ui.weak("conditional/rules");
                    }
                    if ui.small_button("Edit").clicked() {
                        self.edit =
                            Some((choice.clone(), ChoiceForm::existing(source.into(), choice)));
                    }
                    if ui.small_button("Remove").clicked() {
                        self.remove = Some((source.into(), choice.label.clone()));
                    }
                    if self
                        .remove
                        .as_ref()
                        .is_some_and(|pending| pending.0 == source && pending.1 == choice.label)
                    {
                        ui.label("Remove this choice?");
                        if ui.small_button("Confirm").clicked() {
                            self.submit(
                                engine,
                                binding,
                                files,
                                book,
                                Request::Remove {
                                    source: source.into(),
                                    label: choice.label.clone(),
                                },
                            );
                            self.remove = None;
                        }
                        if ui.small_button("Cancel").clicked() {
                            self.remove = None;
                        }
                    }
                    if ui
                        .add_enabled(
                            book.scenes.iter().any(|s| s.id == choice.to),
                            egui::Button::new("Follow choice").small(),
                        )
                        .clicked()
                    {
                        open_scene(files, book, &choice.to);
                    }
                });
            }
        }
        ui.separator();
        ui.label("Add choice");
        self.add.fields(ui, book, false);
        if ui.button("Add choice").clicked() {
            match self.add.rules() {
                Ok(rules) => self.submit(
                    engine,
                    binding,
                    files,
                    book,
                    Request::Add(Box::new(Add {
                        source: self.add.source.trim().into(),
                        label: self.add.label.clone(),
                        target: self.add.target.trim().into(),
                        requires: flags(&self.add.requires),
                        rules,
                    })),
                ),
                Err(error) => self.notice = format!("{error:#}"),
            }
        }
    }

    fn submit(
        &mut self,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: &Book,
        request: Request,
    ) {
        self.notice.clear();
        self.snapshot.evidence = None;
        self.failed = false;
        let expected = self.snapshot.graph.clone();
        match editorial_job(
            engine,
            binding,
            ActionKind::Branches,
            files,
            book,
            move |root, book| execute(root, book, expected.as_deref(), request),
        ) {
            Ok(rx) => self.pending = Some(rx),
            Err(error) => self.notice = error,
        }
    }
}

fn scene_label(book: &Book, id: &str) -> String {
    match book.scenes.iter().find(|scene| scene.id == id) {
        Some(scene) if scene.title.is_empty() => scene.id.clone(),
        Some(scene) => format!("{} · {}", scene.title, scene.id),
        None if id.is_empty() => "Choose a scene".into(),
        None => format!("Missing · {id}"),
    }
}

fn scene_picker(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    book: &Book,
    selected: &mut String,
    fixed: bool,
) {
    ui.label(label);
    if fixed {
        ui.weak(scene_label(book, selected));
        return;
    }
    egui::ComboBox::from_id_salt(id)
        .selected_text(scene_label(book, selected))
        .show_ui(ui, |ui| {
            for scene in &book.scenes {
                ui.selectable_value(selected, scene.id.clone(), scene_label(book, &scene.id));
            }
        });
}

fn open_scene(files: &mut Files, book: &Book, id: &str) {
    if let Some(scene) = book.scenes.iter().find(|scene| scene.id == id) {
        files.open_source(scene.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn storylet_is_atomic_stale_guarded_and_undoable() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mut book = Book::create(root, "Storylet")?;
        book.add_scene(root, "Second")?;
        book.add_scene(root, "Target")?;
        let [first, second, target] = std::array::from_fn(|i| book.scenes[i].id.clone());
        let path = root.join("story/structure.json");
        let raw = format!(
            "{{ \"entry\":{first:?}, \"choices\":{{{first:?}:[{{\"label\":\"Existing\",\"to\":{second:?},\"future_choice\":{{\"keep\":true}}}}]}}, \"future_graph\":{{\"keep\":[1,2]}} }}\n"
        );
        std::fs::write(&path, raw.as_bytes())?;
        let stale = StoryStructure::snapshot(root)?.unwrap();
        let changed = format!("{raw} ");
        std::fs::write(&path, changed.as_bytes())?;
        let offer = || qt_novel::Storylet {
            sources: BTreeSet::from([first.clone(), second.clone()]),
            label: "Visit lantern".into(),
            target: target.clone(),
            requires: None,
            once: false,
        };
        assert!(
            execute(
                root,
                &book,
                Some(&stale),
                Request::Storylet(Box::new(offer()))
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path)?, changed.as_bytes());
        let before = StoryStructure::snapshot(root)?.unwrap();
        let applied = execute(
            root,
            &book,
            Some(&before),
            Request::Storylet(Box::new(offer())),
        )?;
        let saved_bytes = std::fs::read(&path)?;
        let saved = StoryStructure::load(root)?.unwrap();
        assert_eq!(saved.extra["future_graph"], json!({"keep": [1, 2]}));
        assert_eq!(
            saved.choices[&first][0].extra["future_choice"],
            json!({"keep": true})
        );
        for source in [&first, &second] {
            let matches: Vec<_> = saved.choices[source]
                .iter()
                .filter(|choice| choice.label == "Visit lantern" && choice.to == target)
                .collect();
            assert_eq!(matches.len(), 1);
        }
        let undo = applied.history.unwrap();
        let restored = execute(
            root,
            &book,
            applied.graph.as_deref(),
            Request::Restore(undo),
        )?;
        assert_eq!(std::fs::read(&path)?, changed.as_bytes());
        let redo = restored.history.unwrap();
        assert!(redo.redo);
        execute(
            root,
            &book,
            restored.graph.as_deref(),
            Request::Restore(redo),
        )?;
        assert_eq!(std::fs::read(&path)?, saved_bytes);
        Ok(())
    }

    #[test]
    fn reviewed_branch_values_follow_authored_order_and_undo_restores_exact_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let book = Book::create(root, "Branches")?;
        let path = root.join("story/structure.json");
        std::fs::create_dir_all(path.parent().unwrap())?;
        let raw = br#"{ "entry":"scene-001", "endings":["z","a"], "choices":{"scene-001":[{"label":"Loop","to":"scene-001","requires":["z","a"]}]} }
"#;
        std::fs::write(&path, raw)?;
        let snapshot = StoryStructure::snapshot(root)?.unwrap();
        for key in ["/endings/0", "/choices/scene-001/0/requires/0"] {
            let issue = snapshot
                .diagnostic_items(&book)
                .into_iter()
                .find(|i| i.pointer == key)
                .unwrap();
            let preview = execute(root, &book, Some(&snapshot), Request::Inspect(issue))?;
            let (_, pointer, value) = preview.evidence.unwrap();
            assert_eq!(pointer, format!("{}1", key.trim_end_matches('0')));
            assert_eq!(value, r#""a""#);
        }
        let same = execute(
            root,
            &book,
            Some(&snapshot),
            Request::SetEntry("scene-001".into()),
        )?;
        assert!(same.unchanged);
        assert_eq!(std::fs::read(&path)?, raw);
        let edited = execute(
            root,
            &book,
            Some(&snapshot),
            Request::SetDiscoveries {
                scene: "scene-001".into(),
                flags: BTreeSet::from(["new".to_string()]),
            },
        )?;
        let undo = edited.history.unwrap();
        let mut drift = std::fs::read(&path)?;
        drift.push(b' ');
        std::fs::write(&path, &drift)?;
        assert!(
            execute(
                root,
                &book,
                edited.graph.as_deref(),
                Request::Restore(undo.clone())
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path)?, drift);
        drift.pop();
        std::fs::write(&path, drift)?;
        let restored = execute(root, &book, edited.graph.as_deref(), Request::Restore(undo))?;
        assert_eq!(std::fs::read(path)?, raw);
        assert!(restored.history.unwrap().redo);
        Ok(())
    }

    #[test]
    fn stale_graph_refuses_rule_edit_and_rule_edits_keep_unknown_fields() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let book = Book::create(root, "Branches")?;
        let scene = "scene-001";
        let mut graph = StoryStructure::default();
        graph.set_entry(scene);
        graph.add_choice(scene, "Return", scene)?;
        graph
            .extra
            .insert("future_graph".into(), json!({"keep": true}));
        graph.choices.get_mut(scene).unwrap()[0]
            .extra
            .insert("future_choice".into(), json!(["keep"]));
        graph.save(root)?;

        let stale = StoryStructure::snapshot(root)?.unwrap();
        graph
            .discoveries
            .insert(scene.into(), BTreeSet::from(["clue".into()]));
        graph.save(root)?;

        let error = execute(
            root,
            &book,
            Some(&stale),
            Request::ToggleEnding(scene.into()),
        )
        .unwrap_err();
        assert!(error.to_string().contains("Reload branches"));
        assert_eq!(StoryStructure::load(root)?, Some(graph.clone()));

        let expected = graph.choices[scene][0].clone();
        let mut rules = ChoiceRules::default();
        rules.grant.insert("key".into());
        execute(
            root,
            &book,
            StoryStructure::snapshot(root)?.as_ref(),
            Request::Edit(Box::new(Edit {
                source: scene.into(),
                expected,
                label: "Reconsider".into(),
                target: scene.into(),
                requires: BTreeSet::from(["clue".into()]),
                rules,
            })),
        )?;
        let saved = StoryStructure::load(root)?.expect("saved graph");
        assert_eq!(saved.extra["future_graph"], json!({"keep": true}));
        let choice = &saved.choices[scene][0];
        assert_eq!(choice.extra["future_choice"], json!(["keep"]));
        assert_eq!(choice.label, "Reconsider");
        assert!(choice.requires.contains("clue"));
        assert!(choice.rules.grant.contains("key"));

        let mut add_rules = ChoiceRules::default();
        add_rules.forbids.insert("alarm".into());
        add_rules
            .relationships
            .insert("mara>jo".into(), "trust".into());
        execute(
            root,
            &book,
            StoryStructure::snapshot(root)?.as_ref(),
            Request::Add(Box::new(Add {
                source: scene.into(),
                label: "Wait".into(),
                target: scene.into(),
                requires: BTreeSet::from(["clue".into()]),
                rules: add_rules,
            })),
        )?;
        let saved = StoryStructure::load(root)?.expect("saved graph");
        let added = saved.choices[scene]
            .iter()
            .find(|choice| choice.label == "Wait")
            .expect("added choice");
        assert!(added.requires.contains("clue"));
        assert!(added.rules.forbids.contains("alarm"));
        assert_eq!(added.rules.relationships["mara>jo"], "trust");
        Ok(())
    }
}
