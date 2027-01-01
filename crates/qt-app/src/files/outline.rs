//! Novelist navigation over the live editor. Identity and revision checks
//! precede every jump and explicitly reviewed edit.
mod alias;
mod filter;
pub(super) mod group;
mod section;
mod story;
use super::*;
use qt_core::documents::{DocumentAnchor, DocumentVersion, NavigationPage};
use qt_novel::outline::{Heading, headings};
use qt_novel::symbols::{WordingHit, wording_violations};
use qt_runtime::qt_extensions::workbench::UiLease;
use std::sync::Weak;

#[derive(Clone, PartialEq, Eq)]
struct Source {
    root: PathBuf,
    path: PathBuf,
    artifact: Option<qt_core::artifacts::ArtifactId>,
    version: DocumentVersion,
}

impl Source {
    fn verify_disk(
        &self,
        files: &EditorFiles,
        baseline: Option<ContentRevision>,
    ) -> anyhow::Result<ContentRevision> {
        let disk = ContentRevision::from_contents(&files.load(&self.path)?.contents);
        anyhow::ensure!(
            baseline.as_ref() == Some(&disk),
            "The saved document changed. Review it first."
        );
        Ok(disk)
    }

    fn active(files: &Files) -> Option<Self> {
        let doc = files.active()?;
        if !is_markdown(doc.path()) || files.tool(ActionKind::Outline).is_none() {
            return None;
        }
        Some(Self {
            root: files.access.as_ref()?.root().to_owned(),
            path: doc.path().to_owned(),
            artifact: doc.artifact().cloned(),
            version: doc.version(),
        })
    }
}

#[cfg(feature = "outline-probe")]
mod probe;
#[cfg(feature = "outline-probe")]
pub(super) use probe::History;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Headings,
    Story,
    Wording,
}

enum Request {
    Exchange(group::Exchange),
    Filter(filter::Query),
    Move(Box<section::Check>),
    Alias(Box<alias::Check>),
    Wording(String, String),
    Route(Option<String>),
    Search(String),
    Open(Arc<Load>, story::Hit),
    Select(story::Select),
    Story(String, Option<Arc<qt_novel::Book>>),
    #[cfg(feature = "outline-probe")]
    Incremental(String, Option<History>),
    Parse(String),
    Jump(DocumentAnchor),
    Verify,
}
enum Response {
    Exchange(group::Exchange),
    Filter(filter::Matches),
    PreviewAlias(alias::Preview),
    PreviewMove(Box<section::Review>),
    Apply(String, [usize; 2]),
    Wording(Vec<WordingHit>),
    Routes(Vec<String>),
    Projection(Arc<qt_novel::symbols::RouteScope>),
    Hits(Vec<story::Hit>),
    Open(Box<story::Destination>),
    Select(story::Select),
    Story(Box<story::Data>),
    #[cfg(feature = "outline-probe")]
    Indexed(Vec<Heading>, Arc<qt_novel::outline::incremental::Index>),
    Verified,
    Rows(Vec<Heading>),
    Jump(DocumentAnchor),
}

struct Reply {
    source: Source,
    result: Result<(Response, Weak<UiLease>), String>,
}

#[derive(Default)]
pub(super) struct Outline {
    #[cfg(feature = "outline-probe")]
    pub(super) history: Option<History>,
    mode: Mode,
    filter: Option<filter::Filter>,
    phrase: String,
    movement: Option<Box<section::Review>>,
    findings: Vec<WordingHit>,
    route_pin: Option<story::Pin>,
    story: Option<Box<story::Data>>,
    profile: Option<String>,
    filter_id: Option<String>,
    manuscript: Option<Weak<qt_novel::Book>>,
    requested: bool,
    visible: bool,
    focus: bool,
    source: Option<Source>,
    due: Option<Instant>,
    pending: Option<Receiver<Reply>>,
    rows: Vec<Heading>,
    error: Option<String>,
    selected: usize,
    checked: Option<Instant>,
}

impl Files {
    pub fn open_outline(&mut self) {
        self.outline.requested = true;
        self.outline.focus = true;
    }
    pub fn outline_button(&mut self, ui: &mut egui::Ui) {
        if let Some(tool) = self.tool(ActionKind::Outline)
            && ui
                .button(&tool.title)
                .on_hover_text("Headings in this draft")
                .clicked()
        {
            self.open_outline();
        }
    }
    pub fn hide_outline(&mut self) {
        self.outline = Outline::default();
    }
    pub fn finish_outline_frame(&mut self) -> bool {
        let requested = std::mem::take(&mut self.outline.requested);
        if !std::mem::take(&mut self.outline.visible) && !requested {
            self.hide_outline();
        }
        requested
    }
    pub fn outline_panel(&mut self, ui: &mut egui::Ui) {
        let Some(source) = Source::active(self) else {
            self.hide_outline();
            ui.weak("Open a Markdown draft to see its headings.");
            return;
        };
        let mut outline = std::mem::take(&mut self.outline);
        outline.visible = true;
        outline.show(ui, self, source);
        self.outline = outline;
    }
}

impl Outline {
    fn start(&mut self, ui: &egui::Ui, files: &Files, source: Source, request: Request) {
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let Some(doc) = files.active() else { return };
        let valid = doc.revision_marker();
        let story_mode = self.mode == Mode::Story;
        let pin = self
            .story
            .as_ref()
            .map(|d| d.pin.clone())
            .or_else(|| self.route_pin.clone());
        let origin = source.clone();
        let home = files.engine.home().clone();
        let check =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::Outline);
        let ctx = ui.ctx().clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        files.engine.spawn(async move {
            let Ok(slot) = SLOTS.acquire().await else {
                return;
            };
            if tx.is_closed() {
                return;
            }
            let sender = tx.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _slot = slot;
                if valid.strong_count() == 0 || sender.is_closed() {
                    return Err("Draft changed".to_owned());
                }
                // The query acquires its own live grant covering script execution
                // and delivery. Do not lock the same project twice.
                let request = match request {
                    Request::Filter(query) => return query.run(&home, &origin),
                    other => other,
                };
                let lease = Arc::new(check()?);
                if story_mode {
                    lease
                        .require(ActionKind::StoryBible)
                        .map_err(|e| e.to_string())?;
                    if matches!(request, Request::Route(_))
                        || pin.as_ref().is_some_and(|pin| pin.route.is_some())
                    {
                        lease
                            .require(ActionKind::Preview)
                            .map_err(|e| e.to_string())?;
                    }
                    if let Some(pin) = &pin {
                        pin.verify(&origin.root).map_err(|e| e.to_string())?;
                    }
                }
                let value = match request {
                    Request::Filter(_) => return Err("Unexpected outline query".into()),
                    Request::Exchange(exchange) => exchange
                        .verify(&origin, &lease)
                        .map_err(|e| e.to_string())?,
                    Request::Move(check) => check.run(&origin).map_err(|e| format!("{e:#}"))?,
                    Request::Alias(check) => {
                        let pin = pin
                            .as_ref()
                            .filter(|_| story_mode)
                            .ok_or("Refresh story references.")?;
                        let value = check.run(&origin, pin).map_err(|err| format!("{err:#}"))?;
                        pin.verify(&origin.root).map_err(|e| e.to_string())?;
                        value
                    }
                    Request::Route(name) => pin
                        .as_ref()
                        .ok_or("Refresh story references.")?
                        .choose(&origin, name)
                        .map_err(|e| format!("{e:#}"))?,
                    Request::Search(id) => {
                        let pin = pin.as_ref().ok_or("Refresh story references.")?;
                        let hits = pin
                            .search(&origin, &id, || {
                                sender.is_closed() || valid.strong_count() == 0
                            })
                            .map_err(|e| format!("{e:#}"))?;
                        pin.verify(&origin.root).map_err(|e| e.to_string())?;
                        Response::Hits(hits)
                    }
                    Request::Open(load, hit) => {
                        let pin = pin.as_ref().ok_or("Refresh story references.")?;
                        let access = EditorFiles::open(&origin.root).map_err(|e| e.to_string())?;
                        let result = read_target(&access, &home, &load.path, Some(hit.digest))?;
                        pin.verify(&origin.root).map_err(|e| e.to_string())?;
                        Response::Open(Box::new(story::Destination {
                            load,
                            result,
                            span: hit.span,
                        }))
                    }
                    Request::Select(selection) => Response::Select(selection),
                    Request::Story(text, book) => {
                        let mut data = story::Data::read(&origin, &text, book)
                            .map_err(|e| format!("{e:#}"))?;
                        if let Some(pin) = pin
                            && pin.route.is_some()
                        {
                            pin.verify(&origin.root).map_err(|e| e.to_string())?;
                            data.pin.route = pin.route;
                        }
                        Response::Story(Box::new(data))
                    }
                    #[cfg(feature = "outline-probe")]
                    Request::Incremental(text, prior) => probe::parse(text, prior)?,
                    Request::Wording(text, phrase) => Response::Wording(
                        wording_violations(&text, &phrase).map_err(|e| e.to_string())?,
                    ),
                    Request::Parse(text) => Response::Rows(headings(&text)?),
                    Request::Jump(span) => Response::Jump(span),
                    Request::Verify => Response::Verified,
                };
                Ok((value, lease))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let (result, guard) = match result {
                Ok((value, lease)) => (Ok((value, Arc::downgrade(&lease))), Some(lease)),
                Err(error) => (Err(error), None),
            };
            if tx.try_send(Reply { source, result }).is_ok() {
                ctx.request_repaint();
                if guard.is_some() {
                    // Pin the grant through delivery, even for a jump. Expire
                    // it if a suspended window stops consuming responses.
                    let _ = tokio::time::timeout(Duration::from_secs(1), tx.closed()).await;
                }
            }
            drop(guard);
        });
    }

    fn follow(&mut self, source: &Source) {
        if self.source.as_ref() != Some(source) {
            #[cfg(feature = "outline-probe")]
            if self
                .history
                .as_ref()
                .is_some_and(|h| h.at != source.version.revision)
                || self.source.as_ref().is_none_or(|prev| {
                    prev.version.session != source.version.session
                        || prev.root != source.root
                        || prev.path != source.path
                        || prev.artifact != source.artifact
                })
            {
                self.history = None;
            }
            self.pending = None;
            self.story = None;
            if self
                .source
                .as_ref()
                .is_none_or(|s| s.version.session != source.version.session)
            {
                self.route_pin = None;
                self.profile = None;
                self.filter_id = None;
            }
            self.rows.clear();
            self.filter = None;
            self.findings.clear();
            self.movement = None;
            self.selected = 0;
            self.error = None;
            self.source = Some(source.clone());
            self.due = Some(Instant::now() + Duration::from_millis(110));
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, files: &mut Files, source: Source) {
        let available = files.tool(ActionKind::StoryBible).is_some();
        let previous = self.mode;
        if !available && self.mode == Mode::Story {
            self.mode = Mode::Headings;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Headings, "Headings");
            if available {
                ui.selectable_value(&mut self.mode, Mode::Story, "Story");
            }
            ui.selectable_value(&mut self.mode, Mode::Wording, "Wording");
        });
        ui.add(
            egui::Label::new(egui::RichText::new(source.path.display().to_string()).strong())
                .truncate(),
        );
        if self.mode == Mode::Wording {
            ui.weak("Flag this exact phrase in prose · case sensitive");
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.phrase)
                    .hint_text("Phrase to avoid")
                    .char_limit(128)
                    .desired_width(ui.available_width()),
            );
            if previous != self.mode || std::mem::take(&mut self.focus) {
                field.request_focus();
                self.focus = false;
            }
            if field.changed() {
                self.source = None;
            }
        }
        let manuscript = files.novel.as_ref().map(Arc::downgrade);
        if previous != self.mode
            || (self.mode == Mode::Story
                && self.manuscript.as_ref().map(Weak::as_ptr)
                    != manuscript.as_ref().map(Weak::as_ptr))
        {
            self.source = None;
        }
        self.manuscript = manuscript;
        self.follow(&source);
        if let Some(rx) = &self.pending
            && let Ok(reply) = rx.try_recv()
        {
            // Keep the receiver until after upgrading the lease.
            if reply.source == source {
                match reply.result {
                    Ok((response, lease)) => {
                        if let Some(_lease) = lease.upgrade() {
                            self.checked = Some(Instant::now());
                            match response {
                                #[cfg(feature = "outline-probe")]
                                Response::Indexed(rows, index) => {
                                    self.rows = rows;
                                    self.history =
                                        Some(History::new(index, source.version.revision));
                                }
                                Response::Routes(routes) => {
                                    if let Some(data) = &mut self.story {
                                        data.routes = Some(routes);
                                    }
                                }
                                Response::Projection(route) => {
                                    if let Some(data) = &mut self.story {
                                        data.pin.route = Some(route);
                                        self.route_pin = Some(data.pin.clone());
                                        data.routes = None;
                                    }
                                }
                                Response::Hits(hits) => {
                                    if let Some(data) = &mut self.story {
                                        data.hits = Some(hits);
                                    }
                                }
                                Response::Open(target) => {
                                    target.reveal(files);
                                    ui.ctx().request_repaint();
                                }
                                Response::Select(story::Select::Profile(id)) => {
                                    if let Some(data) = &mut self.story {
                                        data.hits = None;
                                        data.names = alias::Names::default();
                                    }
                                    self.profile = Some(id);
                                    self.filter_id = None;
                                }
                                Response::Select(story::Select::References(id)) => {
                                    self.filter_id = Some(id)
                                }
                                Response::Story(data) => self.story = Some(data),
                                Response::Exchange(exchange) => {
                                    if let Err(error) = exchange.commit(files, ui.ctx()) {
                                        self.error = Some(error.to_string());
                                    } else {
                                        self.source = None;
                                        self.pending = None;
                                        return;
                                    }
                                }
                                Response::PreviewAlias(preview) => {
                                    if let Some(data) = &mut self.story {
                                        data.names.preview = Some(preview);
                                    }
                                }
                                Response::PreviewMove(review) => self.movement = Some(review),
                                Response::Apply(text, selection) => {
                                    if files.active().is_some_and(Document::saving) {
                                        self.error = Some(
                                            "Save in progress. Refresh to review again.".into(),
                                        );
                                    } else if let Err(error) = files.commit_review(
                                        ui.ctx(),
                                        source.version.revision,
                                        text,
                                        selection,
                                    ) {
                                        self.error = Some(error.into());
                                    } else {
                                        self.source = None;
                                        files.focus_editor = true;
                                        self.pending = None;
                                        return;
                                    }
                                }
                                Response::Wording(hits) => self.findings = hits,
                                Response::Filter(matches) => {
                                    if let Some(filter) = &mut self.filter {
                                        filter.matches = Some(matches);
                                    }
                                }
                                Response::Verified => {}
                                Response::Rows(rows) => {
                                    #[cfg(feature = "outline-probe")]
                                    {
                                        self.history = None;
                                    }
                                    self.rows = rows;
                                }
                                Response::Jump(span) => {
                                    files.reveal_anchor(span);
                                    ui.ctx().request_repaint();
                                }
                            }
                        } else {
                            #[cfg(feature = "outline-probe")]
                            {
                                self.history = None;
                            }
                            self.source = None;
                            self.story = None;
                            self.rows.clear();
                            ui.ctx().request_repaint();
                        }
                    }
                    Err(error) => {
                        self.story = None;
                        self.rows.clear();
                        #[cfg(feature = "outline-probe")]
                        {
                            self.history = None;
                        }
                        self.route_pin = None;
                        self.filter = None;
                        self.error = Some(error);
                    }
                }
            }
            self.pending = None;
        }
        ui.separator();
        if let Some(error) = &self.error {
            ui.label(error);
            if ui.button("Refresh").clicked() {
                self.source = None;
                ui.ctx().request_repaint();
            }
            return;
        }
        if self.mode == Mode::Wording && self.phrase.trim().is_empty() {
            ui.weak("Local to this outline. Nothing is sent or saved.");
            return;
        }
        if self.pending.is_none()
            && let Some(due) = self.due
        {
            if Instant::now() >= due {
                self.due = None;
                if let Some(doc) = files.active() {
                    let text = doc.text().to_owned();
                    if self.mode == Mode::Wording {
                        self.start(
                            ui,
                            files,
                            source,
                            Request::Wording(text, self.phrase.trim().into()),
                        );
                        return;
                    }
                    if self.mode == Mode::Story {
                        self.start(ui, files, source, Request::Story(text, files.novel.clone()));
                        return;
                    }
                    #[cfg(feature = "outline-probe")]
                    let request = if std::env::var_os("QT_OUTLINE_INCREMENTAL").is_some() {
                        Request::Incremental(text, self.history.clone())
                    } else {
                        Request::Parse(text)
                    };
                    #[cfg(not(feature = "outline-probe"))]
                    let request = Request::Parse(text);
                    self.start(ui, files, source.clone(), request);
                }
            } else {
                ui.ctx()
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }
        // Recheck idle results on a later draw without waking an idle desktop.
        if self.pending.is_none()
            && self.due.is_none()
            && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released())
            && self
                .checked
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.start(ui, files, source.clone(), Request::Verify);
        }
        if self.mode == Mode::Story {
            self.story_list(ui, files, source);
            return;
        }
        if self.mode == Mode::Wording {
            if self.due.is_some() || self.pending.is_some() {
                ui.weak("Checking wording…");
                return;
            }
            ui.weak(format!("{} matches · local rule", self.findings.len()));
            let mut jump = None;
            let height = ui.spacing().interact_size.y.max(26.);
            egui::ScrollArea::vertical()
                .id_salt(("wording", source.version.session))
                .show_rows(ui, height, self.findings.len(), |ui, range| {
                    for hit in &self.findings[range] {
                        let label = format!("Line {} · {}", hit.line, hit.excerpt);
                        if ui
                            .add(egui::Button::new(&label).truncate())
                            .on_hover_text(label)
                            .clicked()
                        {
                            jump = Some(hit.selection);
                        }
                    }
                });
            if let Some(span) = jump {
                let anchor = source.version.anchor(span);
                self.start(ui, files, source, Request::Jump(anchor));
            }
            return;
        }
        if self.rows.is_empty() {
            ui.weak(if self.pending.is_some() || self.due.is_some() {
                "Refreshing outline…"
            } else {
                "No headings in this draft."
            });
            return;
        }
        if self.movement.is_none() && self.filter_ui(ui, files, &source) {
            return;
        }
        self.list(ui, files, source);
    }

    fn list(&mut self, ui: &mut egui::Ui, files: &Files, source: Source) {
        let key = ui.id().with(("outline", source.version.session));
        let mut focus = std::mem::take(&mut self.focus);
        let mut activate = false;
        let selected_id = key.with(self.selected);
        if ui.memory(|m| m.has_focus(selected_id) || m.had_focus_last_frame(selected_id)) {
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    self.selected = (self.selected + 1).min(self.rows.len() - 1);
                    focus = true;
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    self.selected = self.selected.saturating_sub(1);
                    focus = true;
                }
                activate = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            });
        }
        ui.weak("↑ ↓  Navigate    Enter  Go to heading");
        let height = ui.spacing().interact_size.y.max(26.);
        let mut area = egui::ScrollArea::vertical().id_salt(key);
        if focus {
            area = area.vertical_scroll_offset(
                ((height + ui.spacing().item_spacing.y) * self.selected as f32
                    - ui.available_height() / 2.)
                    .max(0.),
            );
        }
        let cursor = files.recovery.cursors.get(&source.path).map_or(0, |p| p[1]);
        let active = self
            .rows
            .partition_point(|r| r.selection[0] <= cursor)
            .checked_sub(1);
        if self.movement.is_some() {
            self.section_controls(ui, files, &source, active);
            return;
        }
        let mut clicked = None;
        area.max_height((ui.available_height() - 64.).max(height))
            .show_rows(ui, height, self.rows.len(), |ui, range| {
                for start in range.clone().step_by(NavigationPage::LIMIT) {
                    let page = NavigationPage::read(
                        source.version,
                        &self.rows,
                        start,
                        range.end - start,
                        |row| {
                            (
                                if row.title.is_empty() {
                                    "Untitled"
                                } else {
                                    &row.title
                                },
                                row.selection,
                            )
                        },
                    );
                    for (i, entry) in (start..).zip(page.rows) {
                        let row = &self.rows[i];
                        let id = key.with(i);
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), height),
                            egui::Sense::hover(),
                        );
                        let response = ui.interact(rect, id, egui::Sense::click());
                        if focus && self.selected == i {
                            response.request_focus();
                        }
                        if response.clicked() {
                            self.selected = i;
                            clicked = Some(entry.anchor);
                        }
                        let selected = active == Some(i);
                        let visuals = ui.style().interact_selectable(&response, selected);
                        if selected || response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(rect, 5., visuals.weak_bg_fill);
                        }
                        if response.has_focus() {
                            // Let the outline consume vertical movement before egui tries
                            // to move focus to a spatial neighbour in a different dock.
                            ui.memory_mut(|m| {
                                m.set_focus_lock_filter(
                                    id,
                                    egui::EventFilter {
                                        vertical_arrows: true,
                                        ..Default::default()
                                    },
                                )
                            });
                            ui.painter().rect_stroke(
                                rect,
                                5.,
                                ui.visuals().selection.stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                        let label = &entry.label;
                        let title = egui::pos2(
                            rect.left() + 6. + 10. * row.depth.saturating_sub(1) as f32,
                            rect.center().y,
                        );
                        let line = ui.painter().text(
                            rect.right_center() - egui::vec2(6., 0.),
                            egui::Align2::RIGHT_CENTER,
                            row.line,
                            egui::TextStyle::Small.resolve(ui.style()),
                            ui.visuals().weak_text_color(),
                        );
                        ui.painter()
                            .with_clip_rect(rect.with_max_x(line.left() - 5.))
                            .text(
                                title,
                                egui::Align2::LEFT_CENTER,
                                label,
                                egui::TextStyle::Body.resolve(ui.style()),
                                visuals.text_color(),
                            );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                true,
                                selected,
                                format!("{label}, line {}", row.line),
                            )
                        });
                        response.on_hover_text(label);
                    }
                }
            });
        let jump = clicked.or_else(|| {
            activate.then(|| source.version.anchor(self.rows[self.selected].selection))
        });
        if let Some(anchor) = jump {
            self.start(ui, files, source, Request::Jump(anchor));
        } else {
            self.section_controls(ui, files, &source, active);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_focus_and_late_results_follow_the_live_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let engine =
            qt_core::Engine::builder(qt_core::config::AgentHome::new(root.join("home")), root)
                .startup_migrations(false)
                .build()
                .unwrap();
        let mut files = Files::new(engine, false);
        files.access = Some(EditorFiles::open(root).unwrap());
        files.actions.push(UiAction {
            id: "test.outline".into(),
            title: "Outline".into(),
            kind: ActionKind::Outline,
        });
        let path = Path::new("draft.md");
        let text = "# First\n\n## The signal";
        files.show_document(path.into(), text.into());
        let source = Source::active(&files).unwrap();
        files.outline = Outline {
            source: Some(source.clone()),
            rows: headings(text).unwrap(),
            focus: true,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let frame = |files: &mut Files, events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| files.outline_panel(ui),
            )
            .drop_without_applying_deltas();
        };
        frame(&mut files, vec![]);
        frame(
            &mut files,
            vec![egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(files.outline.selected, 1);
        let (tx, rx) = async_channel::bounded(1);
        files.outline.pending = Some(rx);
        tx.try_send(Reply {
            source,
            result: Err("obsolete".into()),
        })
        .ok()
        .unwrap();
        let filter = filter::Filter::default();
        let cancelled = filter.cancelled.clone();
        files.outline.filter = Some(filter);
        let doc = files.documents.get_mut(path).unwrap();
        doc.edit(doc.revision(), |s| *s = s.replace("signal", "beacon"))
            .unwrap();
        frame(&mut files, vec![]);
        assert!(tx.is_closed());
        assert!(cancelled.load(std::sync::atomic::Ordering::Acquire));
        assert!(files.outline.filter.is_none());
        assert!(files.outline.rows.is_empty() && files.outline.error.is_none());
        assert!(files.outline.due.is_some());
        let current = Source::active(&files).unwrap();
        let (tx, rx) = async_channel::bounded(1);
        files.outline.pending = Some(rx);
        tx.try_send(Reply {
            source: current,
            result: Err("foreign".into()),
        })
        .ok()
        .unwrap();
        files.show_document("other.md".into(), "# Elsewhere".into());
        frame(&mut files, vec![]);
        assert!(tx.is_closed() && files.outline.error.is_none());
        assert_eq!(files.active().unwrap().text(), "# Elsewhere");
        assert_eq!(
            files.documents.get(path).unwrap().text(),
            "# First\n\n## The beacon"
        );
        // Rebinding while keeping the editor open must discard old matches
        // even if the successor registers a contribution with the same ID.
        files.outline.filter = Some(filter::Filter::default());
        files.bind_tools(&Workbench::default());
        assert!(files.outline.filter.is_none());
    }
}
