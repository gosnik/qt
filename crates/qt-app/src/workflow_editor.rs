//! Project workflow authoring and run history.

mod canvas;
mod fixture;
mod inspector;
mod live;
mod presets;
mod preview;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use egui::{Color32, Context as EguiContext, Pos2, Rect, Ui, Vec2, vec2};
use qt_core::Engine;
use qt_core::model_gateway::ModelGateway;
use qt_core::workflow::providers::{
    ImageCatalogEntry, ModelCatalog, ModelChoice, OpenRouterImages, PlexModels, image_png, supra,
    turnaround,
};
use qt_core::workflow::{
    Endpoint, Link, Node, Position, RunControl, RunManifest, RunRequest, RunStatus,
    SavedPromptTemplate, SavedWorkflow, Workflow, WorkflowRevision, WorkflowStore, WorkflowValue,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Editor {
    open: bool,
    projects: BTreeMap<PathBuf, Project>,
}

struct Project {
    store: Option<WorkflowStore>,
    files: Vec<String>,
    templates: Vec<SavedPromptTemplate>,
    id: String,
    revision: Option<WorkflowRevision>,
    doc: Workflow,
    dirty: bool,
    undo: Vec<(Workflow, bool)>,
    selected: Option<String>,
    selected_link: Option<Link>,
    linking: Option<Endpoint>,
    pending_link: Option<(Link, Link)>,
    pending_model: Option<(String, ModelChoice)>,
    new_model: Option<live::NewModel>,
    image_catalog: Vec<ImageCatalogEntry>,
    image_endpoints: Option<(String, ModelCatalog)>,
    prompt_choices: Option<(String, Vec<ModelChoice>)>,
    plex_catalog: Option<ModelCatalog>,
    gateway: ModelGateway,
    zoom: f32,
    pan: Vec2,
    canvas: Option<Rect>,
    drag_before: Option<(Workflow, bool)>,
    pending: Option<async_channel::Receiver<Result<Update>>>,
    notice: Option<(String, bool)>,
    run: Option<Arc<RunManifest>>,
    running: Option<Running>,
    history: Vec<String>,
    preview: Option<preview::Preview>,
}

struct Running {
    cancel: CancellationToken,
    updates: watch::Receiver<Option<Arc<RunManifest>>>,
    finished: async_channel::Receiver<Result<RunManifest>>,
}

enum Update {
    Opened(WorkflowStore, Vec<String>, Result<Vec<SavedPromptTemplate>>),
    Templates(Vec<SavedPromptTemplate>, bool),
    Loaded(String, SavedWorkflow, Vec<String>),
    Saved(String, WorkflowRevision, Vec<String>),
    Imported(Vec<(Node, Position)>, Vec<String>),
    Attempt(RunManifest),
    Preview(String, preview::Loaded),
    ImageCatalog(Vec<ImageCatalogEntry>),
    ImageEndpoints(String, ModelCatalog),
    PromptChoices(String, Vec<ModelChoice>),
    PlexCatalog(ModelCatalog),
}

impl Project {
    fn new(engine: &Engine) -> Self {
        Self {
            store: None,
            files: vec![],
            templates: vec![],
            id: String::new(),
            revision: None,
            doc: Workflow::new("Untitled workflow"),
            dirty: false,
            undo: vec![],
            selected: None,
            selected_link: None,
            linking: None,
            pending_link: None,
            pending_model: None,
            new_model: None,
            image_catalog: Vec::new(),
            image_endpoints: None,
            prompt_choices: None,
            plex_catalog: None,
            gateway: ModelGateway::plex_defaults(&engine.global_settings()),
            zoom: 1.0,
            pan: Vec2::ZERO,
            canvas: None,
            drag_before: None,
            pending: None,
            notice: None,
            run: None,
            running: None,
            history: vec![],
            preview: None,
        }
    }
}

impl Editor {
    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn has_unsaved(&self) -> bool {
        self.projects.values().any(|project| project.dirty)
    }

    pub fn busy(&self) -> bool {
        self.projects
            .values()
            .any(|project| project.pending.is_some() || project.running.is_some())
    }

    pub fn has_runs(&self) -> bool {
        self.projects
            .values()
            .any(|project| project.running.is_some())
    }

    pub fn cancel_runs(&self) {
        for run in self
            .projects
            .values()
            .filter_map(|project| project.running.as_ref())
        {
            run.cancel.cancel();
        }
    }

    pub fn draw(
        &mut self,
        ctx: &EguiContext,
        engine: &Engine,
        viewport: &mut crate::viewport::Viewport,
    ) {
        for project in self.projects.values_mut() {
            project.poll(ctx);
        }
        if !self.open {
            return;
        }
        let project = self
            .projects
            .entry(engine.cwd().to_owned())
            .or_insert_with(|| Project::new(engine));
        project.canvas = None;
        if project.store.is_none() && project.pending.is_none() && project.notice.is_none() {
            project.open_store(ctx, engine);
        }
        let mut open = self.open;
        let bounds = ctx.content_rect();
        egui::Window::new("AI workflows")
            .id(egui::Id::new("qt-ai-workflows"))
            .open(&mut open)
            .default_width((bounds.width() - 56.0).clamp(520.0, 1040.0))
            .default_height((bounds.height() - 130.0).clamp(390.0, 720.0))
            .min_width(445.0)
            .show(ctx, |ui| project.ui(ui, engine, viewport));
        self.open = open;
    }

    pub fn receive_files(&mut self, ctx: &EguiContext, engine: &Engine, paths: &[&Path]) -> bool {
        if !self.open || paths.is_empty() {
            return false;
        }
        let Some(project) = self.projects.get_mut(engine.cwd()) else {
            return false;
        };
        let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) else {
            return false;
        };
        let Some(canvas) = project.canvas.filter(|r| r.contains(pointer)) else {
            return false;
        };
        if project.pending.is_some() || project.running.is_some() {
            project.error("Finish the current workflow operation before importing a file");
            return true;
        }
        let Some(store) = project.store.clone() else {
            return false;
        };
        let position = project.world(canvas, pointer);
        const COLUMN_WIDTH: f32 = 206.0;
        const ROW_HEIGHT: f32 = 106.0;
        let available = (canvas.right() - pointer.x) / project.zoom;
        let columns = ((available / COLUMN_WIDTH) as usize).clamp(1, 3);
        let paths: Vec<_> = paths.iter().map(|path| path.to_path_buf()).collect();
        let root = engine.cwd().to_owned();
        project.background(ctx, engine, move || {
            let root = root.canonicalize()?;
            let mut imported = Vec::new();
            let mut errors = Vec::new();
            for path in paths {
                match import_node(&store, &root, &path) {
                    Ok(node) => {
                        let index = imported.len();
                        let position = Position {
                            x: position.x + (index % columns) as f32 * COLUMN_WIDTH,
                            y: position.y + (index / columns) as f32 * ROW_HEIGHT,
                        };
                        imported.push((node, position));
                    }
                    Err(error) => errors.push(format!("{}: {error:#}", path.display())),
                }
            }
            Ok(Update::Imported(imported, errors))
        });
        true
    }
}

fn import_node(store: &WorkflowStore, root: &Path, input: &Path) -> Result<Node> {
    let path = input.canonicalize()?;
    ensure!(path.starts_with(root), "Choose an asset inside the project");
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("Invalid asset filename")?;
    let media = match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => ("image", "image/png"),
        Some("jpg" | "jpeg") => ("image", "image/jpeg"),
        Some("webp") => ("image", "image/webp"),
        Some("glb") => ("mesh", "model/gltf-binary"),
        Some("npz") => ("geometry", supra::GEOMETRY_MIME),
        Some("json") if name.ends_with(".alignment.json") => ("alignment", supra::ALIGNMENT_MIME),
        Some("json") if name.ends_with(".pixal3d-views.json") => {
            ("camera_rig", turnaround::RIG_MIME)
        }
        _ => {
            anyhow::bail!(
                "Expected an image, GLB, geometry NPZ, .alignment.json or .pixal3d-views.json record"
            )
        }
    };
    ensure!(std::fs::metadata(&path)?.is_file(), "Choose a regular file");
    let asset = if matches!(media.0, "alignment" | "camera_rig") {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?
            .take(16 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if media.0 == "alignment" {
            supra::validate_alignment_record(&bytes)?;
        } else {
            turnaround::validate_rig(&bytes)?;
        }
        store.retain_asset(bytes.as_slice())?
    } else {
        store.retain_asset(std::fs::File::open(&path)?)?
    };
    let value = WorkflowValue::Artifact {
        asset,
        kind: media.0.into(),
        format: media.1.into(),
        metadata: BTreeMap::new(),
        items: None,
    };
    Ok(presets::input(
        name,
        media.0,
        presets::spec(media.0, media.1),
        value,
    ))
}

impl Project {
    fn open_store(&mut self, ctx: &EguiContext, engine: &Engine) {
        let opening = engine.open_workflow_store();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let ctx = ctx.clone();
        engine.spawn(async move {
            let result = async {
                let store = opening.await??;
                tokio::task::spawn_blocking(move || {
                    Ok(Update::Opened(
                        store.clone(),
                        store.list()?,
                        store.prompt_templates(),
                    ))
                })
                .await?
            }
            .await;
            let _ = tx.send(result).await;
            ctx.request_repaint();
        });
    }

    fn background(
        &mut self,
        ctx: &EguiContext,
        engine: &Engine,
        task: impl FnOnce() -> Result<Update> + Send + 'static,
    ) {
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let ctx = ctx.clone();
        engine.spawn(async move {
            let result = tokio::task::spawn_blocking(task)
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = tx.send(result).await;
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &EguiContext) {
        if let Some(result) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.pending = None;
            match result {
                Ok(Update::Opened(store, files, templates)) => {
                    self.store = Some(store);
                    self.files = files;
                    match templates {
                        Ok(templates) => self.templates = templates,
                        Err(error) => self.error(error.to_string()),
                    }
                }
                Ok(Update::Templates(templates, saved)) => {
                    self.templates = templates;
                    if saved {
                        self.notice = Some(("Prompt template saved".into(), false));
                    }
                }
                Ok(Update::Loaded(id, saved, history)) => {
                    self.reset(saved.document);
                    self.id = id;
                    self.revision = Some(saved.revision);
                    self.history = history;
                }
                Ok(Update::Saved(id, revision, files)) => {
                    self.id = id;
                    self.revision = Some(revision);
                    self.files = files;
                    self.dirty = false;
                    // Undo entries were dirty relative to the old saved revision.
                    for (_, dirty) in &mut self.undo {
                        *dirty = true;
                    }
                    self.notice = Some(("Workflow saved".into(), false));
                }
                Ok(Update::Imported(nodes, errors)) => {
                    self.add_many(nodes);
                    if !errors.is_empty() {
                        self.error(errors.join("\n"));
                    }
                }
                Ok(Update::Attempt(run)) => {
                    self.preview = None;
                    self.run = Some(Arc::new(run));
                }
                Ok(Update::Preview(hash, loaded)) => {
                    self.preview = Some(preview::Preview::new(ctx, hash, loaded));
                }
                Ok(Update::ImageCatalog(entries)) => {
                    self.notice =
                        Some((format!("{} OpenRouter image models", entries.len()), false));
                    self.image_catalog = entries;
                    self.image_endpoints = None;
                }
                Ok(Update::ImageEndpoints(model, catalog)) => {
                    self.notice = Some((
                        format!("{} routable OpenRouter endpoints", catalog.choices.len()),
                        catalog.choices.is_empty(),
                    ));
                    self.image_endpoints = Some((model, catalog));
                }
                Ok(Update::PromptChoices(connection, choices)) => {
                    self.notice = Some((
                        format!("{} prompt writers available", choices.len()),
                        choices.is_empty(),
                    ));
                    self.prompt_choices = Some((connection, choices));
                }
                Ok(Update::PlexCatalog(catalog)) => {
                    self.notice = Some((
                        format!("{} supported Plex models", catalog.choices.len()),
                        catalog.choices.is_empty(),
                    ));
                    self.plex_catalog = Some(catalog);
                }
                Err(error) => self.error(format!("{error:#}")),
            }
        }
        if let Some(job) = &mut self.running {
            if let Some(run) = job.updates.borrow_and_update().as_ref() {
                self.run = Some(Arc::clone(run));
            }
            if let Ok(result) = job.finished.try_recv() {
                self.running = None;
                match result {
                    Ok(run) => {
                        self.history.retain(|id| id != &run.id);
                        self.history.insert(0, run.id.clone());
                        self.notice = Some((
                            format!("Run {}", status_label(&run.status)),
                            run.status == RunStatus::Failed,
                        ));
                        self.run = Some(Arc::new(run));
                    }
                    Err(error) => self.error(format!("{error:#}")),
                }
            }
        }
    }

    fn reset(&mut self, doc: Workflow) {
        self.doc = doc;
        self.revision = None;
        self.dirty = false;
        self.undo.clear();
        self.selected = None;
        self.selected_link = None;
        self.linking = None;
        self.pending_link = None;
        self.pending_model = None;
        self.new_model = None;
        self.run = None;
        self.history.clear();
        self.preview = None;
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
        self.notice = None;
    }

    fn error(&mut self, message: impl Into<String>) {
        self.notice = Some((message.into(), true));
    }

    fn snapshot(&self) -> (Workflow, bool) {
        (self.doc.clone(), self.dirty)
    }

    fn commit(&mut self, before: (Workflow, bool)) {
        if before.0 == self.doc {
            return;
        }
        if self.undo.len() == 64 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.dirty = true;
    }

    fn add(&mut self, node: Node, position: Position) {
        self.add_many(vec![(node, position)]);
    }

    fn add_many(&mut self, nodes: Vec<(Node, Position)>) {
        if nodes.is_empty() {
            return;
        }
        let before = self.snapshot();
        let mut last = None;
        for (node, position) in nodes {
            let id = qt_core::util::short_id();
            self.doc.nodes.insert(id.clone(), node);
            self.doc.positions.insert(id.clone(), position);
            last = Some(id);
        }
        self.selected = last;
        self.selected_link = None;
        self.commit(before);
    }

    fn add_turnaround(&mut self, model: Node, position: Position) -> Result<()> {
        let mut document = self.doc.clone();
        let pack = qt_core::util::short_id();
        let reconstruction = qt_core::util::short_id();
        let output = qt_core::util::short_id();
        for (id, node, offset) in [
            (&pack, turnaround::pack_node(), 0.0),
            (&reconstruction, model, 240.0),
            (
                &output,
                presets::output(presets::spec("mesh", "model/gltf-binary")),
                480.0,
            ),
        ] {
            document.nodes.insert(id.clone(), node);
            document.positions.insert(
                id.clone(),
                Position {
                    x: position.x + offset,
                    y: position.y,
                },
            );
        }
        for ((source, source_port), (target, target_port)) in [
            ((&pack, "views"), (&reconstruction, "views")),
            ((&reconstruction, "mesh"), (&output, "output")),
        ] {
            document.connect(
                Link {
                    from: Endpoint {
                        node: source.clone(),
                        port: source_port.into(),
                    },
                    to: Endpoint {
                        node: target.clone(),
                        port: target_port.into(),
                    },
                },
                None,
            )?;
        }
        let before = (std::mem::replace(&mut self.doc, document), self.dirty);
        self.selected = Some(output);
        self.selected_link = None;
        self.commit(before);
        Ok(())
    }

    fn toolbar(&mut self, ui: &mut Ui, engine: &Engine) {
        ui.horizontal_wrapped(|ui| {
            let idle = self.pending.is_none() && self.running.is_none();
            ui.add_enabled_ui(idle, |ui| {
                egui::ComboBox::from_id_salt("workflow-documents")
                    .selected_text(if self.revision.is_some() {
                        self.id.as_str()
                    } else {
                        "Unsaved workflow"
                    })
                    .show_ui(ui, |ui| {
                        if ui
                            .add_enabled(!self.dirty, egui::Button::new("New workflow"))
                            .clicked()
                        {
                            self.reset(Workflow::new("Untitled workflow"));
                            self.id.clear();
                        }
                        let mut load = None;
                        for id in &self.files {
                            if ui.add_enabled(!self.dirty, egui::Button::new(id)).clicked() {
                                load = Some(id.clone());
                            }
                        }
                        if let (Some(id), Some(store)) = (load, self.store.clone()) {
                            let (tx, rx) = async_channel::bounded(1);
                            self.pending = Some(rx);
                            let ctx = ui.ctx().clone();
                            engine.spawn(async move {
                                let result = async {
                                    let load_store = store.clone();
                                    let load_id = id.clone();
                                    let saved = tokio::task::spawn_blocking(move || {
                                        load_store.load(&load_id)
                                    })
                                    .await??
                                    .context("Workflow disappeared")?;
                                    let history = store.list_runs(&id).await?;
                                    Ok(Update::Loaded(id, saved, history))
                                }
                                .await;
                                let _ = tx.send(result).await;
                                ctx.request_repaint();
                            });
                        }
                    })
                    .response
                    .on_hover_text("Save or undo pending changes before switching workflows.");
                if self.revision.is_none() {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.id)
                            .hint_text("Workflow ID")
                            .desired_width(112.0),
                    );
                }
                if ui
                    .add_enabled(
                        self.dirty || self.revision.is_none(),
                        egui::Button::new("Save"),
                    )
                    .clicked()
                    && let Some(store) = self.store.clone()
                {
                    let id = if self.id.trim().is_empty() {
                        format!("workflow-{}", qt_core::util::short_id())
                    } else {
                        self.id.trim().into()
                    };
                    let expected = self.revision.clone();
                    let doc = self.doc.clone();
                    self.background(ui.ctx(), engine, move || {
                        let revision = store.save(&id, expected.as_ref(), &doc)?;
                        Ok(Update::Saved(id, revision, store.list()?))
                    });
                }
                if ui
                    .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo"))
                    .clicked()
                    && let Some((doc, dirty)) = self.undo.pop()
                {
                    self.doc = doc;
                    self.dirty = dirty;
                    self.linking = None;
                    self.pending_link = None;
                    self.selected_link = None;
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.pending.is_none() && self.running.is_none(), |ui| {
                let position = Position {
                    x: 24.0 + self.doc.nodes.len() as f32 * 30.0,
                    y: 28.0 + (self.doc.nodes.len() % 5) as f32 * 40.0,
                };
                ui.menu_button("Add node", |ui| {
                    if ui.button("Input text").clicked() {
                        self.add(
                            presets::input(
                                "Text input",
                                "text",
                                presets::spec("text", "text/plain"),
                                WorkflowValue::Text {
                                    text: String::new(),
                                },
                            ),
                            position,
                        );
                        ui.close();
                    }
                    if ui.button("Model").clicked() {
                        self.add(presets::Profile::Text.node(), position);
                        ui.close();
                    }
                    for task in [
                        live::ModelTask::Image,
                        live::ModelTask::Reconstruction,
                        live::ModelTask::Turnaround,
                    ] {
                        if ui.button(task.label()).clicked() {
                            self.open_task(task, position);
                            ui.close();
                        }
                    }
                    if ui.button("Prompt template").clicked() {
                        self.add(presets::template(), position);
                        ui.close();
                    }
                    if ui.button("Prepare observations").clicked() {
                        self.add(supra::preparation_node(), position);
                        ui.close();
                    }
                    if ui.button("Pack calibrated views").clicked() {
                        self.add(turnaround::pack_node(), position);
                        ui.close();
                    }
                    if ui.button("Convert image to PNG").clicked() {
                        self.add(image_png::node(), position);
                        ui.close();
                    }
                    ui.menu_button("Output", |ui| {
                        for (kind, mime) in [
                            ("text", "text/plain"),
                            ("image", "image/png"),
                            ("mesh", "model/gltf-binary"),
                        ] {
                            if ui.button(kind).clicked() {
                                self.add(presets::output(presets::spec(kind, mime)), position);
                                ui.close();
                            }
                        }
                    });
                    if self.doc.nodes.is_empty() && ui.button("Fixture example").clicked() {
                        self.example();
                        ui.close();
                    }
                });
                if let Some(id) = self
                    .selected
                    .clone()
                    .filter(|id| self.doc.nodes.contains_key(id))
                {
                    if ui.button("Check selected").clicked() {
                        match self.doc.plan(&id) {
                            Ok(plan) => {
                                self.notice =
                                    Some((format!("{} nodes ready", plan.order.len()), false))
                            }
                            Err(issues) => self.error(
                                issues
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            ),
                        }
                    }
                    if ui.button("Run selected").clicked() {
                        self.start(ui.ctx(), engine, Some(id), None);
                    }
                }
            });
            if let Some(job) = &self.running
                && ui.button("Cancel run").clicked()
            {
                job.cancel.cancel();
            }
            if self.running.is_some()
                && let Some(job_id) = self.run.as_ref().and_then(|run| {
                    run.nodes
                        .values()
                        .find(|node| node.status == RunStatus::Running)
                        .and_then(|node| node.job_id.as_ref())
                })
                && ui
                    .small_button("Copy active job ID")
                    .on_hover_text(job_id)
                    .clicked()
            {
                ui.ctx().copy_text(job_id.clone());
            }
            ui.separator();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                self.zoom = (self.zoom / 1.2).max(0.35);
            }
            if ui.button("+").on_hover_text("Zoom in").clicked() {
                self.zoom = (self.zoom * 1.2).min(2.4);
            }
            if ui.button("Reset view").clicked() {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.pending.is_none() && self.running.is_none(), |ui| {
                for (label, node) in [
                    (
                        "Text input",
                        presets::input(
                            "Text input",
                            "text",
                            presets::spec("text", "text/plain"),
                            WorkflowValue::Text {
                                text: String::new(),
                            },
                        ),
                    ),
                    ("Model", presets::Profile::Text.node()),
                    ("Prompt template", presets::template()),
                ] {
                    ui.dnd_drag_source(ui.id().with(("workflow-palette", label)), node, |ui| {
                        ui.label(label)
                            .on_hover_text("Drag onto the workflow canvas")
                    });
                }
            });
        });
    }

    fn ui(&mut self, ui: &mut Ui, engine: &Engine, viewport: &mut crate::viewport::Viewport) {
        if self.store.is_none() {
            if let Some((notice, _)) = &self.notice {
                ui.label(notice);
            } else {
                ui.spinner();
            }
            return;
        }
        self.toolbar(ui, engine);
        ui.separator();
        let available = ui.available_size();
        let gap = ui.spacing().item_spacing.x;
        let inspector_width = (available.x * 0.31).clamp(180.0, 310.0);
        let canvas_width = (available.x - inspector_width - gap).max(220.0);
        let height = (available.y - 68.0).max(270.0);
        ui.horizontal_top(|ui| {
            let enabled = self.running.is_none() && self.pending.is_none();
            self.canvas_ui(ui, vec2(canvas_width, height), enabled);
            ui.allocate_ui_with_layout(
                vec2(inspector_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_width(inspector_width);
                    egui::ScrollArea::vertical()
                        .id_salt("workflow-properties")
                        .max_height(height)
                        .show(ui, |ui| {
                            ui.add_enabled_ui(enabled, |ui| self.inspector(ui, engine, viewport));
                        });
                },
            );
        });
        if let Some((message, is_error)) = &self.notice {
            let color = if *is_error {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().text_color()
            };
            ui.colored_label(color, message);
        }
    }
}

fn status_label(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Queued => "queued",
        RunStatus::Running => "running",
        RunStatus::Succeeded => "succeeded",
        RunStatus::Failed => "failed",
        RunStatus::Blocked => "blocked",
        RunStatus::Cancelled => "cancelled",
    }
}
