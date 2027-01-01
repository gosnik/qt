//! Egui front end for governed memory. All store work stays behind the
//! runtime's `/memory` command, which schedules it on the engine runtime.

mod manage;

use async_channel::{Receiver, Sender};
use qt_memory::{
    MemoryRuntime,
    review::{
        HydratedReview, ReviewActionKind, ReviewActionRecord, ReviewBatchItem, ReviewBatchPreview,
        ReviewItem, ReviewMutationPreview,
    },
    settings::MemorySettingsPatch,
    slash::{SlashMemoryAction, SlashMemoryResponse, memory_slash_command, run_skill_scan},
    views::{dashboard as dash, review as rv},
};
use qt_runtime::Runtime;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Explorer,
    Review,
    Settings,
    Skills,
    Context,
    Operations,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Explorer => "Memories",
            Self::Review => "Review inbox",
            Self::Settings => "Settings",
            Self::Skills => "Skills",
            Self::Context => "Context pack",
            Self::Operations => "Operations",
        }
    }
}

enum Response {
    Slash(SlashMemoryResponse),
    Reviews(Result<Vec<ReviewItem>, String>),
    Detail(Result<Box<HydratedReview>, String>),
    Preview(Result<Box<ReviewMutationPreview>, String>),
    History(Result<Vec<ReviewActionRecord>, String>),
    BatchPreview(Result<ReviewBatchPreview, String>),
    Applied(Result<String, String>),
    Managed(Result<(), String>),
    Memories(Result<Vec<qt_memory::model::MemoryEntry>, String>),
    MemoryDetail(Result<Box<dash::MemoryDetail>, String>),
    Graph(Result<dash::GraphData, String>),
    Source(
        Result<
            (
                qt_memory::model::SourceRecord,
                Vec<qt_memory::model::SourceEvent>,
            ),
            String,
        >,
    ),
    Context(Result<dash::ContextBuildResult, String>),
    Lines(Result<Vec<String>, String>),
    Capture(Result<(String, Vec<String>), String>),
    Evidence(Result<String, String>),
    SettingsSaved(Result<(), String>),
}

/// Project-local memory dashboard. The core store remains authoritative; this
/// view retains only query text, transcript-like results, and page selection.
pub(super) struct Memory {
    tx: Sender<Response>,
    rx: Receiver<Response>,
    page: Page,
    query: String,
    remember: String,
    skill_folder: String,
    output: Vec<String>,
    busy: bool,
    retry_command: bool,
    notice: String,
    reviews: Vec<ReviewItem>,
    selected_review: String,
    settings_json: String,
    saved_memory: Option<Value>,
    detail: Option<HydratedReview>,
    edit: String,
    preview: Option<ReviewMutationPreview>,
    history: Vec<ReviewActionRecord>,
    history_open: bool,
    filter: String,
    review_status: usize,
    selected_batch: std::collections::BTreeSet<String>,
    batch_preview: Option<ReviewBatchPreview>,
    memories: Vec<qt_memory::model::MemoryEntry>,
    management: Option<manage::Editor>,
    refresh_list: bool,
    memory_detail: Option<dash::MemoryDetail>,
    graph: Option<dash::GraphData>,
    source: Option<(
        qt_memory::model::SourceRecord,
        Vec<qt_memory::model::SourceEvent>,
    )>,
    context: Option<dash::ContextBuildResult>,
    graph_open: bool,
    pending_session: Option<String>,
    capture_text: String,
    capture_preview: Option<String>,
    reload_reviews: bool,
    reload_settings: bool,
    evidence: Option<String>,
}

impl Default for Memory {
    fn default() -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            tx,
            rx,
            page: Page::Overview,
            query: String::new(),
            remember: String::new(),
            skill_folder: String::new(),
            output: Vec::new(),
            busy: false,
            retry_command: false,
            notice: String::new(),
            reviews: Vec::new(),
            selected_review: String::new(),
            settings_json: String::new(),
            saved_memory: None,
            detail: None,
            edit: String::new(),
            preview: None,
            history: Vec::new(),
            history_open: false,
            filter: String::new(),
            review_status: 0,
            selected_batch: Default::default(),
            batch_preview: None,
            memories: Vec::new(),
            management: None,
            refresh_list: false,
            memory_detail: None,
            graph: None,
            source: None,
            context: None,
            graph_open: false,
            pending_session: None,
            capture_text: String::new(),
            capture_preview: None,
            reload_reviews: false,
            reload_settings: false,
            evidence: None,
        }
    }
}

/// Only recognize the application's session URI scheme. The desktop verifies
/// the returned ID against the current project's session list before navigation.
fn session_from_uri(uri: &str) -> Option<String> {
    let id = uri.strip_prefix("qt-session://")?.split('/').next()?;
    (!id.is_empty()).then(|| id.to_owned())
}

impl Memory {
    pub(super) fn take_session(&mut self) -> Option<String> {
        self.pending_session.take()
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        self.poll();
        if self.refresh_list && !self.busy {
            self.refresh_list = false;
            self.load_memories(runtime);
            self.notice = "Memory change recorded.".into();
        }
        if self.reload_reviews {
            self.reload_reviews = false;
            self.load_reviews(runtime);
        }
        if self.reload_settings {
            self.reload_settings = false;
            self.load_settings(runtime);
        }
        ui.horizontal_wrapped(|ui| {
            for page in [
                Page::Overview,
                Page::Explorer,
                Page::Review,
                Page::Settings,
                Page::Skills,
                Page::Context,
                Page::Operations,
            ] {
                if ui
                    .selectable_label(self.page == page, page.label())
                    .clicked()
                {
                    self.page = page;
                    self.refresh(runtime);
                }
            }
        });
        ui.separator();
        if self.retry_command {
            ui.label(if self.busy {
                "Memory is busy. Retry the /memory command after this operation finishes."
            } else {
                "Memory is ready. Retry the /memory command that was skipped."
            });
        }
        if self.busy {
            ui.disable();
            ui.spinner();
            ui.small("Working…");
        }
        if !self.notice.is_empty() {
            ui.small(&self.notice);
        }
        match self.page {
            Page::Overview => self.overview(ui, runtime),
            Page::Explorer => self.explorer(ui, runtime),
            Page::Review => self.review(ui, runtime),
            Page::Settings => self.settings(ui, runtime),
            Page::Skills => self.skills(ui, runtime),
            Page::Context => self.context_ui(ui, runtime),
            Page::Operations => self.operations(ui, runtime),
        }
        if !self.output.is_empty() {
            ui.separator();
            ui.strong("Result");
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    for line in &self.output {
                        ui.monospace(line);
                    }
                });
        }
    }

    /// Execute the same parser and governance path as `/memory` in chat.
    pub(super) fn command(&mut self, runtime: &Runtime, args: &str) {
        if self.busy {
            self.retry_command = true;
            return;
        }
        self.retry_command = false;
        self.busy = true;
        self.notice.clear();
        let context = runtime.memory_slash_context();
        let args = args.to_owned();
        let tx = self.tx.clone();
        let engine = runtime.engine().clone();
        engine.spawn(async move {
            let mut response = memory_slash_command(&context, &args).await;
            if let Some(SlashMemoryAction::ScanSkills { folder, recursive }) =
                response.action.clone()
                && let Some(memory) = context.runtime.clone()
            {
                let containment = (!context.allow_external_filesystem_access)
                    .then_some(context.workspace_root.clone());
                let mut lines = tokio::task::spawn_blocking(move || {
                    run_skill_scan(&memory, &folder, recursive, containment, |_| {})
                })
                .await
                .unwrap_or_else(|e| vec![format!("Memory skill scan worker failed: {e}")]);
                response.lines.append(&mut lines);
                response.action = None;
            }
            let _ = tx.send(Response::Slash(response)).await;
        });
    }

    fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.busy = false;
            match event {
                Response::Slash(response) => {
                    self.output = response.lines;
                    if let Some(action) = response.action {
                        self.apply_action(action);
                    }
                }
                Response::Detail(Ok(detail)) => {
                    self.edit = rv::candidate_content(&detail);
                    self.detail = Some(*detail);
                    self.preview = None;
                }
                Response::Preview(Ok(preview)) => self.preview = Some(*preview),
                Response::History(Ok(history)) => self.history = history,
                Response::BatchPreview(Ok(preview)) => self.batch_preview = Some(preview),
                Response::Applied(Ok(message)) => {
                    self.notice = message;
                    self.preview = None;
                    self.batch_preview = None;
                    self.detail = None;
                    self.selected_review.clear();
                    self.selected_batch.clear();
                    self.reviews.clear();
                    self.reload_reviews = true;
                }
                Response::Managed(Ok(())) => {
                    self.management = None;
                    self.memory_detail = None;
                    self.source = None;
                    self.evidence = None;
                    self.graph = None;
                    self.graph_open = false;
                    self.reviews.clear();
                    self.detail = None;
                    self.preview = None;
                    self.batch_preview = None;
                    self.refresh_list = true;
                }
                Response::Managed(Err(error)) => self.notice = error,
                Response::Memories(Ok(memories)) => self.memories = memories,
                Response::MemoryDetail(Ok(detail)) => self.memory_detail = Some(*detail),
                Response::Graph(Ok(graph)) => self.graph = Some(graph),
                Response::Source(Ok(source)) => self.source = Some(source),
                Response::Context(Ok(context)) => self.context = Some(context),
                Response::Lines(Ok(lines)) => self.output = lines,
                Response::Evidence(Ok(text)) => self.evidence = Some(text),
                Response::Evidence(Err(error)) => self.notice = error,
                Response::SettingsSaved(Ok(())) => {
                    self.reload_settings = true;
                    self.notice =
                        "Memory settings saved; changes apply to the next runtime.".into();
                }
                Response::SettingsSaved(Err(error)) => {
                    self.notice = format!("Could not save settings: {error}");
                }
                Response::Capture(Ok((text, lines))) => {
                    self.capture_preview = Some(text);
                    self.output = lines;
                }
                Response::Capture(Err(error)) => {
                    self.capture_preview = None;
                    self.notice = error;
                }
                Response::Detail(Err(e))
                | Response::Preview(Err(e))
                | Response::History(Err(e))
                | Response::BatchPreview(Err(e))
                | Response::Applied(Err(e))
                | Response::Memories(Err(e))
                | Response::MemoryDetail(Err(e))
                | Response::Graph(Err(e))
                | Response::Source(Err(e))
                | Response::Context(Err(e))
                | Response::Lines(Err(e)) => self.notice = e,
                Response::Reviews(Ok(reviews)) => self.reviews = reviews,
                Response::Reviews(Err(error)) => {
                    self.notice = format!("Could not load review inbox: {error}")
                }
            }
        }
    }

    fn apply_action(&mut self, action: SlashMemoryAction) {
        self.page = match &action {
            SlashMemoryAction::OpenMenu | SlashMemoryAction::OpenDashboard => Page::Overview,
            SlashMemoryAction::OpenSettings => Page::Settings,
            SlashMemoryAction::OpenReviewInbox => Page::Review,
            SlashMemoryAction::PickSkillFolder | SlashMemoryAction::ScanSkills { .. } => {
                Page::Skills
            }
        };
        if self.page == Page::Review {
            self.reload_reviews = true;
        }
        if self.page == Page::Settings {
            self.reload_settings = true;
        }
        if let SlashMemoryAction::ScanSkills { folder, recursive } = action {
            self.skill_folder = folder.display().to_string();
            self.notice = format!("Skill scan requested (recursive: {recursive}).");
        }
    }

    fn refresh(&mut self, runtime: &Runtime) {
        let command = match self.page {
            Page::Overview => "status",
            Page::Explorer => {
                self.load_memories(runtime);
                return;
            }
            Page::Review => {
                self.load_reviews(runtime);
                return;
            }
            Page::Settings => {
                self.load_settings(runtime);
                return;
            }
            Page::Skills => return,
            Page::Context => return,
            Page::Operations => return,
        };
        self.command(runtime, command);
    }
    fn overview(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Memory health");
        ui.label("Scope-aware statistics, Dreaming state, and attention signals.");
        if ui.button("Refresh status").clicked() {
            self.command(runtime, "status");
        }
        if ui.button("Run Dream cycle").clicked() {
            self.command(runtime, "dream run");
        }
    }
    /// Run store operations off the UI thread using the current runtime scope.
    fn task<F>(&mut self, runtime: &Runtime, work: F)
    where
        F: FnOnce(&MemoryRuntime) -> Response + Send + 'static,
    {
        if self.busy {
            return;
        }
        let Some(memory) = runtime.memory().map(|memory| memory.runtime().clone()) else {
            self.notice = "Built-in memory is disabled for this runtime.".into();
            return;
        };
        self.busy = true;
        self.notice.clear();
        let tx = self.tx.clone();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || work(&memory))
                .await
                .unwrap_or_else(|e| Response::Applied(Err(e.to_string())));
            let _ = tx.send(result).await;
        });
    }

    fn load_memories(&mut self, runtime: &Runtime) {
        let filter = self.query.clone();
        self.task(runtime, move |memory| {
            Response::Memories(
                dash::memories(
                    memory,
                    &dash::MemoryFilter {
                        query: filter,
                        ..Default::default()
                    },
                )
                .map_err(|e| e.to_string()),
            )
        });
    }

    fn explorer(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Memory explorer");
        if self.management.is_some() {
            self.management(ui, runtime);
            return;
        }
        self.manage_button(ui, runtime);
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.query);
            if ui.button("Search").clicked() {
                self.load_memories(runtime);
            }
            if ui
                .button(if self.graph_open { "List" } else { "Graph" })
                .clicked()
            {
                self.graph_open = !self.graph_open;
                if self.graph_open {
                    let query = self.query.clone();
                    self.task(runtime, move |memory| {
                        Response::Graph(
                            dash::graph(
                                memory,
                                &dash::MemoryFilter {
                                    query,
                                    ..Default::default()
                                },
                                "",
                                500,
                            )
                            .map_err(|e| e.to_string()),
                        )
                    });
                }
            }
        });
        if self.graph_open {
            if let Some(graph) = &self.graph {
                ui.label(format!(
                    "{} nodes · {} visible links",
                    graph.nodes.len(),
                    graph.edges.len()
                ));
                let layout = dash::graph_layout(graph);
                let width = ui.available_width().max(60.0);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, 260.0), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                let (zoom, offset_x, offset_y) =
                    dash::fit_view(&layout, rect.width(), rect.height());
                let position = |node: &dash::NodeLayout| {
                    egui::pos2(
                        rect.left() + offset_x + node.x * zoom,
                        rect.top() + offset_y + node.y * zoom,
                    )
                };
                for edge in &graph.edges {
                    if let (Some(from), Some(to)) =
                        (layout.get(&edge.from_id), layout.get(&edge.to_id))
                    {
                        painter.line_segment(
                            [position(from), position(to)],
                            egui::Stroke::new(1.0, ui.visuals().weak_text_color()),
                        );
                    }
                }
                let mut clicked = None;
                for node in &graph.nodes {
                    if let Some(point) = layout.get(&node.id) {
                        let center = position(point);
                        let radius = (point.radius * zoom).clamp(3.0, 24.0);
                        painter.circle_filled(center, radius, ui.visuals().selection.bg_fill);
                        let response = ui.interact(
                            egui::Rect::from_center_size(
                                center,
                                egui::Vec2::splat((radius * 2.0).max(12.0)),
                            ),
                            ui.id().with(("memory-node", &node.id)),
                            egui::Sense::click(),
                        );
                        if response.on_hover_text(&node.label).clicked() {
                            clicked = Some(node.id.clone());
                        }
                    }
                }
                let nodes: Vec<_> = graph
                    .nodes
                    .iter()
                    .map(|n| (n.id.clone(), n.label.clone()))
                    .collect();
                if let Some(id) = clicked {
                    self.load_memory_detail(runtime, id);
                }
                ui.collapsing("Accessible graph nodes", |ui| {
                    for (id, label) in nodes {
                        if ui.button(label).clicked() {
                            self.load_memory_detail(runtime, id);
                        }
                    }
                });
            }
        } else {
            let rows: Vec<_> = self
                .memories
                .iter()
                .map(|m| (m.id.clone(), m.content.clone()))
                .collect();
            for (id, content) in rows {
                if ui.button(rv::text_excerpt(&content, 120)).clicked() {
                    self.load_memory_detail(runtime, id);
                }
            }
        }
        if let Some(detail) = &self.memory_detail {
            ui.separator();
            ui.strong(&detail.entry.id);
            for (label, value) in dash::memory_rows(&detail.entry) {
                ui.label(format!("{label}: {value}"));
            }
            ui.label(format!("Source: {}", detail.entry.provenance.source_uri));
            ui.label(format!("Span: {}", detail.entry.provenance.source_span));
            let session = if detail.entry.scope.session.is_empty() {
                session_from_uri(&detail.entry.provenance.source_uri).unwrap_or_default()
            } else {
                detail.entry.scope.session.clone()
            };
            let open_session =
                !session.is_empty() && ui.button(format!("Open session {session}")).clicked();
            let source_id = if detail.entry.provenance.source_id.is_empty() {
                detail.entry.provenance.source_uri.clone()
            } else {
                detail.entry.provenance.source_id.clone()
            };
            let inspect = !source_id.is_empty() && ui.button("Inspect source and events").clicked();
            let uri = detail.entry.provenance.source_uri.clone();
            let read_file = uri.starts_with("file:") && ui.button("Read local evidence").clicked();
            for revision in &detail.revisions {
                ui.small(dash::revision_line(revision));
            }
            if inspect {
                self.load_source(runtime, source_id);
            }
            if open_session {
                self.pending_session = Some(session);
            }
            if read_file {
                self.read_evidence(runtime, uri);
            }
        }
        if let Some((source, events)) = &self.source {
            ui.separator();
            ui.strong("Source history");
            for (label, value) in dash::source_rows(source) {
                ui.label(format!("{label}: {value}"));
            }
            for event in events {
                ui.small(dash::source_event_line(event));
            }
            if let Some(session) = session_from_uri(&source.uri)
                && ui
                    .button(format!("Open source session {session}"))
                    .clicked()
            {
                self.pending_session = Some(session);
            }
        }
        if let Some(text) = &self.evidence {
            ui.collapsing("Local source evidence", |ui| {
                ui.monospace(text);
            });
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.remember)
                .hint_text("Memory to record")
                .desired_rows(3),
        );
        if ui.button("Remember").clicked() && !self.remember.trim().is_empty() {
            self.command(runtime, &format!("remember {}", self.remember.trim()));
            self.remember.clear();
        }
    }

    fn load_memory_detail(&mut self, runtime: &Runtime, id: String) {
        self.source = None;
        self.evidence = None;
        self.task(runtime, move |memory| {
            Response::MemoryDetail(
                dash::memory_detail(memory, &id)
                    .map(Box::new)
                    .map_err(|e| e.to_string()),
            )
        });
    }

    fn read_evidence(&mut self, runtime: &Runtime, uri: String) {
        let context = runtime.memory_slash_context();
        let access = rv::EvidenceAccess {
            cwd: context.cwd,
            workspace_root: context.workspace_root,
            allow_external_filesystem_access: context.allow_external_filesystem_access,
        };
        self.task(runtime, move |_| {
            Response::Evidence(
                rv::source_evidence_path(&uri, &access)
                    .ok_or_else(|| {
                        "Source is outside the allowed workspace or unavailable.".to_owned()
                    })
                    .and_then(|path| rv::read_source_evidence(&path).map_err(|e| e.to_string())),
            )
        });
    }

    fn load_source(&mut self, runtime: &Runtime, id: String) {
        self.task(runtime, move |memory| {
            Response::Source(
                (|| {
                    let source = dash::sources(memory)?
                        .into_iter()
                        .find(|s| s.id == id || s.uri == id)
                        .ok_or_else(|| {
                            qt_memory::error::MemoryError::invalid("Source is unavailable")
                        })?;
                    let events = dash::source_events(memory, &source.id)?;
                    Ok((source, events))
                })()
                .map_err(|e: qt_memory::error::MemoryError| e.to_string()),
            )
        });
    }

    fn review(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Review inbox");
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.filter);
            let statuses = ["Pending", "Accepted", "Rejected", "Deferred", "All"];
            let previous = self.review_status;
            egui::ComboBox::from_id_salt("review-status")
                .selected_text(statuses[self.review_status])
                .show_ui(ui, |ui| {
                    for (index, status) in statuses.iter().enumerate() {
                        ui.selectable_value(&mut self.review_status, index, *status);
                    }
                });
            if previous != self.review_status {
                self.selected_batch.clear();
                self.batch_preview = None;
                self.detail = None;
                self.preview = None;
                self.load_reviews(runtime);
            }
            if ui.button("Refresh").clicked() {
                self.load_reviews(runtime);
            }
            if ui.selectable_label(self.history_open, "History").clicked() {
                self.history_open = !self.history_open;
                if self.history_open {
                    self.load_history(runtime);
                }
            }
        });
        if self.history_open {
            for record in &self.history {
                let (title, subtitle) = rv::history_row(record);
                ui.label(title);
                ui.small(subtitle);
                for line in rv::history_receipt_lines(record) {
                    ui.small(line);
                }
            }
        }
        let filter = self.filter.to_lowercase();
        let rows: Vec<_> = self
            .reviews
            .iter()
            .filter(|r| {
                format!("{} {} {}", r.kind, r.reason, r.id)
                    .to_lowercase()
                    .contains(&filter)
            })
            .cloned()
            .collect();
        for review in rows {
            ui.horizontal(|ui| {
                let mut checked = self.selected_batch.contains(&review.id);
                if ui.checkbox(&mut checked, "").changed() {
                    if checked {
                        self.selected_batch.insert(review.id.clone());
                    } else {
                        self.selected_batch.remove(&review.id);
                    }
                    self.batch_preview = None;
                }
                if ui
                    .selectable_label(
                        self.selected_review == review.id,
                        format!("{} · {} · {}", review.priority, review.kind, review.reason),
                    )
                    .clicked()
                {
                    let id = review.id.clone();
                    self.selected_review = id.clone();
                    self.detail = None;
                    self.preview = None;
                    self.task(runtime, move |memory| {
                        Response::Detail(
                            memory
                                .reviews()
                                .review_detail(&id)
                                .map(Box::new)
                                .map_err(|e| e.to_string()),
                        )
                    });
                }
            });
        }
        if !self.selected_batch.is_empty() && ui.button("Preview batch approval").clicked() {
            let items = rv::batch_items(&self.selected_batch, ReviewActionKind::Approve);
            self.task(runtime, move |memory| {
                Response::BatchPreview(
                    memory
                        .reviews()
                        .preview_review_batch(&items)
                        .map_err(|e| e.to_string()),
                )
            });
        }
        if let Some(preview) = &self.batch_preview {
            ui.label(format!("Batch preview · {} items", preview.items.len()));
            for warning in &preview.warnings {
                ui.label(warning);
            }
            for item in &preview.items {
                ui.collapsing(&item.review_id, |ui| {
                    for change in &item.changes {
                        ui.label(format!(
                            "{} · {} · {}",
                            change.operation, change.record_type, change.record_id
                        ));
                        ui.monospace(&change.after_json);
                    }
                    for warning in &item.warnings {
                        ui.label(warning);
                    }
                });
            }
            if preview.applicable && ui.button("Confirm batch approval").clicked() {
                let mut items: Vec<ReviewBatchItem> =
                    rv::batch_items(&self.selected_batch, ReviewActionKind::Approve);
                let token = preview.idempotency_token.clone();
                rv::confirm_batch(&mut items, preview);
                self.task(runtime, move |memory| {
                    Response::Applied(
                        memory
                            .reviews()
                            .apply_review_batch(items, token)
                            .map(|r| format!("Batch completed: {} results", r.items.len()))
                            .map_err(|e| e.to_string()),
                    )
                });
            }
        }
        if let Some(detail) = &self.detail {
            ui.separator();
            for (label, value) in rv::review_text(detail) {
                ui.strong(label);
                ui.label(value);
            }
            for line in rv::evidence_lines(detail) {
                ui.small(line);
            }
            ui.label("Proposed wording");
            if ui
                .add(egui::TextEdit::multiline(&mut self.edit).desired_rows(4))
                .changed()
            {
                self.preview = None;
            }
            let mut requested = None;
            ui.horizontal_wrapped(|ui| {
                for (label, kind, key) in [
                    (
                        "Preview approval · Ctrl+Shift+F8",
                        ReviewActionKind::Approve,
                        egui::Key::F8,
                    ),
                    (
                        "Preview edit and approve · Ctrl+Shift+F9",
                        ReviewActionKind::EditAndApprove,
                        egui::Key::F9,
                    ),
                    (
                        "Preview rejection · Ctrl+Shift+F10",
                        ReviewActionKind::Reject,
                        egui::Key::F10,
                    ),
                ] {
                    if rv::actionable(detail, kind)
                        && (ui.button(label).clicked()
                            || ui.input_mut(|i| {
                                i.consume_key(
                                    egui::Modifiers {
                                        ctrl: true,
                                        shift: true,
                                        ..Default::default()
                                    },
                                    key,
                                )
                            }))
                    {
                        requested = Some(kind);
                    }
                }
            });
            if let Some(kind) = requested {
                let detail = detail.clone();
                let edit = self.edit.clone();
                self.preview = None;
                self.task(runtime, move |memory| {
                    let result =
                        rv::base_action(&detail, kind, &memory.scope()).and_then(|mut action| {
                            if kind == ReviewActionKind::EditAndApprove {
                                rv::apply_content(&mut action, &edit);
                            }
                            memory
                                .reviews()
                                .preview_review(&detail.item.id, action)
                                .map_err(|e| e.to_string())
                        });
                    Response::Preview(result.map(Box::new))
                });
            }
        }
        if let Some(preview) = &self.preview {
            ui.separator();
            ui.strong("Decision preview");
            if let Some(detail) = &self.detail {
                for line in rv::decision_summary(detail, preview) {
                    ui.label(line);
                }
            }
            for warning in &preview.warnings {
                ui.label(format!("Warning: {warning}"));
            }
            if preview.applicable && ui.button("Confirm this decision").clicked() {
                let id = preview.review_id.clone();
                let mut action = preview.action.clone();
                rv::confirm_action(&mut action, preview);
                self.task(runtime, move |memory| {
                    Response::Applied(
                        memory
                            .reviews()
                            .apply_review_action(&id, action)
                            .map(|result| rv::receipt_lines(&id, &result).join(" · "))
                            .map_err(|e| e.to_string()),
                    )
                });
            }
        }
    }

    fn load_history(&mut self, runtime: &Runtime) {
        self.task(runtime, |memory| {
            Response::History(
                memory
                    .reviews()
                    .review_history(None, 100)
                    .map_err(|e| e.to_string()),
            )
        });
    }
    fn context_ui(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Context pack");
        ui.text_edit_singleline(&mut self.query);
        if ui.button("Build preview").clicked() {
            let input = dash::ContextBuild {
                query: self.query.clone(),
                ..Default::default()
            };
            self.task(runtime, move |memory| {
                Response::Context(dash::build_context(memory, &input).map_err(|e| e.to_string()))
            });
        }
        if let Some(context) = &self.context {
            ui.label(format!(
                "{} / {} tokens · {} omitted",
                context.used_tokens, context.budget_tokens, context.omitted
            ));
            ui.monospace(&context.markdown);
            ui.collapsing("Selection explanation", |ui| {
                for line in &context.explanation {
                    ui.label(line);
                }
                for line in &context.warnings {
                    ui.label(line);
                }
            });
        }
    }

    fn operations(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Memory operations");
        for (label, audit) in [("System and capture status", false), ("Audit log", true)] {
            if ui.button(label).clicked() {
                self.task(runtime, move |memory| {
                    Response::Lines(if audit {
                        dash::audit_lines(memory, 100).map_err(|e| e.to_string())
                    } else {
                        Ok(dash::system_lines(memory))
                    })
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Retrieval status").clicked() {
                self.task(runtime, |memory| {
                    Response::Lines(Ok(dash::retrieval_lines(memory)))
                });
            }
        });
        ui.separator();
        ui.strong("Capture text");
        if ui
            .add(egui::TextEdit::multiline(&mut self.capture_text).desired_rows(4))
            .changed()
        {
            self.capture_preview = None;
        }
        if ui.button("Preview candidates").clicked() && !self.capture_text.trim().is_empty() {
            let text = self.capture_text.clone();
            let snapshot = text.clone();
            self.task(runtime, move |memory| {
                Response::Capture(
                    dash::process_text(memory, &text, "", Vec::new(), true)
                        .map(|result| {
                            let mut lines = vec![format!(
                                "Capture preview: {} candidates",
                                result.candidates.len()
                            )];
                            lines.extend(
                                result
                                    .candidates
                                    .iter()
                                    .map(|c| format!("{} · {}", c.memory_type, c.content)),
                            );
                            (snapshot, lines)
                        })
                        .map_err(|e| e.to_string()),
                )
            });
        }
        if self.capture_preview.as_ref() == Some(&self.capture_text)
            && ui.button("Store candidates").clicked()
        {
            let text = self.capture_text.clone();
            self.capture_preview = None;
            self.task(runtime, move |memory| {
                Response::Lines(
                    dash::process_text(memory, &text, "", Vec::new(), false)
                        .map(|result| {
                            vec![format!("Stored {} candidates", result.stored_ids.len())]
                        })
                        .map_err(|e| e.to_string()),
                )
            });
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Memory settings");
        let parsed = serde_json::from_str::<Value>(&self.settings_json).ok();
        if let Some(mut value) = parsed
            && let Ok(patch) = MemorySettingsPatch::from_settings(&value)
        {
            let full = MemorySettingsPatch::defaults().merged(&patch).to_json();
            let mut changed = false;
            for (key, label) in [
                ("enabled", "Enable memory"),
                ("automaticRecall", "Automatic recall"),
                ("automaticCapture", "Automatic capture"),
            ] {
                let mut current = full[key].as_bool().unwrap_or(false);
                if ui.checkbox(&mut current, label).changed() {
                    value["memory"][key] = Value::Bool(current);
                    changed = true;
                }
            }
            for (key, label) in [
                ("contextTokenBudget", "Context token budget"),
                ("candidateLimit", "Candidate limit"),
            ] {
                let mut current = full[key].as_u64().unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.add(egui::DragValue::new(&mut current)).changed() {
                        value["memory"][key] = Value::from(current);
                        changed = true;
                    }
                });
            }
            let mut policy = full["recallPolicy"]
                .as_str()
                .unwrap_or("balanced")
                .to_owned();
            egui::ComboBox::from_label("Recall policy")
                .selected_text(&policy)
                .show_ui(ui, |ui| {
                    for option in ["strict", "balanced", "broad"] {
                        ui.selectable_value(&mut policy, option.to_string(), option);
                    }
                });
            if full["recallPolicy"].as_str() != Some(&policy) {
                value["memory"]["recallPolicy"] = Value::String(policy);
                changed = true;
            }
            ui.separator();
            ui.strong("Capture settings");
            let mut model = full["capture"]["model"].as_str().unwrap_or("").to_owned();
            ui.horizontal(|ui| {
                ui.label("Capture model");
                if ui.text_edit_singleline(&mut model).changed() {
                    value["memory"]["capture"]["model"] = if model.trim().is_empty() {
                        Value::Null
                    } else {
                        Value::String(model.clone())
                    };
                    changed = true;
                }
                ui.weak("Empty uses keyword extraction");
            });
            for (key, label) in [
                ("timeoutMs", "Capture timeout"),
                ("maxModelInputTokens", "Capture input limit"),
                ("maxEvidenceChars", "Capture evidence limit"),
            ] {
                let mut current = full["capture"][key].as_u64().unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.label(label);
                    if ui.add(egui::DragValue::new(&mut current)).changed() {
                        value["memory"]["capture"][key] = Value::from(current);
                        changed = true;
                    }
                });
            }
            let mut fail_open = full["capture"]["failOpen"].as_bool().unwrap_or(true);
            if ui.checkbox(&mut fail_open, "Capture fail-open").changed() {
                value["memory"]["capture"]["failOpen"] = Value::Bool(fail_open);
                changed = true;
            }
            for spec in qt_memory::views::settings_editor::setting_specs_for_model(
                full.pointer("/prehandler/model").and_then(Value::as_str),
            ) {
                if let qt_memory::views::settings_editor::SettingKind::Prompt { default } =
                    spec.kind
                {
                    let path = format!(
                        "/{}",
                        spec.key.trim_start_matches("memory.").replace('.', "/")
                    );
                    let custom = full.pointer(&path).and_then(Value::as_str);
                    let is_custom = custom.is_some();
                    let mut prompt = custom.unwrap_or(default).to_owned();
                    ui.push_id(spec.id, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(spec.label);
                            ui.weak(if is_custom { "Custom" } else { "Built-in" });
                            if ui
                                .add_enabled(is_custom, egui::Button::new("Reset to default"))
                                .clicked()
                                && let Some(field) = value["memory"].pointer_mut(&path)
                            {
                                *field = Value::Null;
                                changed = true;
                            }
                        });
                        ui.weak(spec.description);
                        if ui
                            .add(egui::TextEdit::multiline(&mut prompt).desired_rows(4))
                            .changed()
                            && let Some((section, key)) =
                                path.trim_start_matches('/').split_once('/')
                        {
                            value["memory"][section][key] = Value::String(prompt);
                            changed = true;
                        }
                    });
                }
            }
            if changed {
                self.settings_json = serde_json::to_string_pretty(&value).unwrap_or_default();
            }
        }
        ui.collapsing("Advanced settings JSON", |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.settings_json)
                    .desired_rows(12)
                    .code_editor(),
            );
        });
        if ui.button("Save validated settings").clicked() {
            match serde_json::from_str::<Value>(&self.settings_json)
                .map_err(|e| e.to_string())
                .and_then(|mut value| {
                    // Apply reset only on Save so an empty draft stays editable.
                    for spec in qt_memory::views::settings_editor::setting_specs_for_model(
                        value
                            .pointer("/memory/prehandler/model")
                            .and_then(Value::as_str),
                    ) {
                        if let qt_memory::views::settings_editor::SettingKind::Prompt { default } =
                            spec.kind
                            && let Some((parent, name)) = spec.key.rsplit_once('.')
                            && let Some(object) = value
                                .pointer_mut(&format!("/{}", parent.replace('.', "/")))
                                .and_then(Value::as_object_mut)
                            && object.get(name).is_some_and(|v| {
                                v.is_null()
                                    || v.as_str()
                                        .is_some_and(|s| s.trim().is_empty() || s == default)
                            })
                        {
                            object.remove(name);
                        }
                    }
                    MemorySettingsPatch::from_settings(&value)
                        .and_then(|patch| patch.validate())
                        .map(|_| value)
                        .map_err(|e| e.to_string())
                }) {
                Ok(value) => {
                    self.busy = true;
                    self.notice.clear();
                    let engine = runtime.engine().clone();
                    let expected = self.saved_memory.clone();
                    let tx = self.tx.clone();
                    engine.clone().spawn(async move {
                        let result = tokio::task::spawn_blocking(move || {
                            let result = engine.try_update_settings(|settings| {
                                anyhow::ensure!(settings.raw().get("memory") == expected.as_ref(),
                                    "Memory settings changed elsewhere. Reopen Settings to review them.");
                                let memory = value.get("memory").filter(|v| v.is_object())
                                    .ok_or_else(|| anyhow::anyhow!("Expected a memory settings object"))?;
                                settings.raw_mut().insert("memory".into(), memory.clone());
                                Ok(())
                            });
                            if result.is_err() { engine.reload_settings(); }
                            result.map_err(|error| format!("{error:#}"))
                        })
                        .await
                        .unwrap_or_else(|error| Err(format!("Settings worker stopped: {error}")));
                        let _ = tx.send(Response::SettingsSaved(result)).await;
                    });
                }
                Err(error) => self.notice = format!("Invalid memory settings: {error}"),
            }
        }
    }
    fn skills(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        ui.heading("Skill memory import");
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.skill_folder);
            if ui.button("Scan recursively").clicked() {
                let arg = self.skill_folder.trim();
                if arg.is_empty() {
                    self.command(runtime, "scan-skills");
                } else {
                    self.command(runtime, &format!("scan-skills recursive {}", arg));
                }
            }
        });
    }

    fn load_reviews(&mut self, runtime: &Runtime) {
        if self.busy {
            return;
        }
        self.busy = true;
        let Some(memory) = runtime.memory().map(|memory| memory.runtime().clone()) else {
            self.busy = false;
            self.notice = "Built-in memory is disabled for this runtime.".into();
            return;
        };
        let statuses = match self.review_status {
            0 => vec![qt_memory::model::ReviewStatus::Pending],
            1 => vec![qt_memory::model::ReviewStatus::Accepted],
            2 => vec![qt_memory::model::ReviewStatus::Rejected],
            3 => vec![qt_memory::model::ReviewStatus::Deferred],
            _ => qt_memory::model::ReviewStatus::ALL.to_vec(),
        };
        let tx = self.tx.clone();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                memory
                    .reviews()
                    .review_items(&qt_memory::review::ReviewQuery {
                        statuses,
                        limit: 200,
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Response::Reviews(result)).await;
        });
    }

    fn load_settings(&mut self, runtime: &Runtime) {
        // The advanced editor must not display credentials or unrelated settings.
        let settings = runtime.engine().global_settings();
        self.saved_memory = settings.raw().get("memory").cloned();
        let memory = self
            .saved_memory
            .clone()
            .unwrap_or_else(|| serde_json::json!({}));
        self.settings_json = serde_json::to_string_pretty(&serde_json::json!({"memory": memory}))
            .unwrap_or_default();
    }
}

#[test]
fn busy_command_does_not_replace_pending_results_or_replay_on_completion() {
    use qt_runtime::{RunMode, RuntimeOptions};
    let root = tempfile::tempdir().unwrap();
    let runtime = Runtime::build(RuntimeOptions {
        agent_home: Some(root.path().join("home")),
        mode: RunMode::Interactive,
        ..RuntimeOptions::new(root.path())
    })
    .unwrap();
    let mut panel = Memory {
        busy: true,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let paint = |panel: &mut Memory| {
        let mut output = ctx.run_ui(Default::default(), |ui| panel.ui(ui, &runtime));
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    panel.command(&runtime, "settings");
    assert!(paint(&mut panel).contains("Memory is busy"));
    panel
        .tx
        .try_send(Response::Lines(Ok(vec!["First operation finished".into()])))
        .unwrap();
    let ready = paint(&mut panel);
    assert!(
        ready.contains("Memory is ready") && ready.contains("First operation finished"),
        "{ready}"
    );
    assert!(panel.page == Page::Overview && !panel.busy);
    panel.command(&runtime, "settings");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while panel.busy && std::time::Instant::now() < until {
        panel.poll();
        std::thread::yield_now();
    }
    assert!(panel.page == Page::Settings && !panel.retry_command);
    runtime.shutdown(std::time::Duration::from_secs(1));
}
