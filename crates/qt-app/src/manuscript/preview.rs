//! Reader snapshot with explicit route saves and separate author actions.
use super::{ActionKind, Files, UiBinding, authorize};
use anyhow::{Context, Result, ensure};
use qt_core::{Conversation, Engine};
use qt_novel::{Reader, ReaderPage, ReadingRoute, ReviewMode, RouteReview, Viewpoint};
use std::{path::Path, sync::Arc};

struct Journey {
    lifetime: Arc<()>,
    reader: Arc<Reader>,
    route: ReadingRoute,
    page: ReaderPage,
    inventory: Result<std::collections::BTreeMap<String, String>>,
}
impl Journey {
    fn open(root: &Path, name: Option<&str>) -> Result<Self> {
        let (reader, route) = if let Some(name) = name {
            Reader::resume(root, name)?
        } else {
            let reader = Reader::load(root)?;
            let route = reader
                .route()
                .context("Add a scene or set the entry scene in Branches first.")?;
            (reader, route)
        };
        Ok(Self::from_reader(reader, route))
    }
    fn from_reader(reader: Reader, route: ReadingRoute) -> Self {
        let (page, inventory) = reader.route_page_with_inventory(&route);
        Self {
            lifetime: Arc::new(()),
            reader: Arc::new(reader),
            route,
            page,
            inventory,
        }
    }
}

#[derive(Clone)]
enum Review {
    Prose(RouteReview),
    Evidence {
        route: ReadingRoute,
        who: Viewpoint,
        shown: String,
        question: Option<String>,
        prompt: String,
    },
}
impl Review {
    fn system(&self) -> &'static str {
        match self {
            Self::Prose(review) => review.system(),
            Self::Evidence {
                question: Some(_), ..
            } => qt_novel::QUESTION_SYSTEM,
            Self::Evidence { .. } => qt_novel::CONTINUITY_REVIEW_SYSTEM,
        }
    }
    fn prompt(&self) -> &str {
        match self {
            Self::Prose(review) => review.prompt(),
            Self::Evidence { prompt, .. } => prompt,
        }
    }
    fn verify(&self, root: &Path) -> Result<()> {
        match self {
            Self::Prose(review) => review.verify(root),
            Self::Evidence {
                route,
                who,
                shown,
                question,
                prompt,
            } => {
                let current = match question {
                    Some(text) => route.assistant_prompt(root, who, shown, text)?,
                    None => route.continuity_review_prompt(root, who, shown)?,
                };
                ensure!(current == *prompt, "Viewpoint changed. Preview it again.");
                Ok(())
            }
        }
    }
    fn findings(&self, reply: &str) -> Result<Response> {
        match self {
            Self::Prose(review) => {
                let items = review.parse(reply)?;
                Ok(if items.is_empty() {
                    Response::Advice("No findings.".into())
                } else {
                    Response::Findings(findings::Findings::new(items))
                })
            }
            Self::Evidence {
                question: Some(_), ..
            } => {
                ensure!(
                    !reply.trim().is_empty() && reply.len() <= 65536,
                    "Expected a short answer to the question."
                );
                Ok(Response::Advice(reply.trim().to_owned()))
            }
            Self::Evidence { route, shown, .. } => route
                .checked_continuity_review(shown, reply)
                .map(Response::Advice),
        }
    }
}

mod arrival;
mod compare;
mod contract;
mod fact;
mod findings;
mod history;
mod model_reader;
mod playtest;
mod threads;
mod variant;
use history::History;

enum Request {
    Arrival(Box<arrival::Action>),
    Threads(
        Arc<Reader>,
        ReadingRoute,
        Option<(Arc<qt_novel::ThreadBoard>, qt_novel::ThreadAction)>,
    ),
    ReaderTurn(Arc<Reader>, ReadingRoute),
    SendTurn(Arc<qt_novel::ModelTurn>, qt_core::ModelRef),
    Playtest(Arc<Reader>, usize),
    PreviewFact(
        Arc<Reader>,
        ReadingRoute,
        Box<qt_novel::RouteFact>,
        Option<qt_novel::FactReveals>,
        Vec<qt_novel::DiscoveryRequirement>,
    ),
    ApproveFact(Arc<Reader>, Arc<qt_novel::FactPreview>),
    PreviewVariant(Arc<Reader>, ReadingRoute, String, qt_novel::ProseVariant),
    ApproveVariant(Arc<Reader>, ReadingRoute, Arc<qt_novel::VariantPreview>),
    RemoveVariant(Arc<Reader>, ReadingRoute),
    Contract(Arc<Reader>, ReadingRoute),
    SaveContract(
        Arc<Reader>,
        ReadingRoute,
        qt_novel::ContractPin,
        Option<Box<qt_novel::PassageContract>>,
    ),
    CompareMemory(Arc<Reader>, ReadingRoute, String),
    Compare(Arc<Reader>, ReadingRoute, String, Viewpoint),
    Discovery(ReadingRoute, Option<Viewpoint>),
    History(Arc<Reader>, ReadingRoute),
    Source(Arc<Reader>, String),
    Open(Option<String>),
    List,
    Save(ReadingRoute, String),
    ExportRoute(ReadingRoute, String),
    View(ReadingRoute, Viewpoint),
    Question(ReadingRoute, Viewpoint, String, String),
    Prose(Arc<Reader>, ReadingRoute, ReviewMode, bool),
    Send(Review, qt_core::ModelRef),
    Decide(Arc<qt_novel::ReviewedFinding>, qt_novel::ReviewDecision),
}
enum Dispatch {
    Reader(
        Arc<qt_novel::ModelTurn>,
        tokio::task::JoinHandle<Result<String>>,
    ),
    Local(Response),
    Review(Review, tokio::task::JoinHandle<Result<String>>),
}
enum Response {
    Arrival(Arc<qt_novel::story_ledger::ArrivalReview>),
    Threads(Arc<qt_novel::ThreadBoard>),
    Turn(Arc<qt_novel::ModelTurn>),
    Reaction(Box<qt_novel::ModelReaction>),
    Playtest(Box<qt_novel::PlayReport>),
    Fact(Arc<qt_novel::FactPreview>),
    ApprovedFact,
    Variant(Arc<qt_novel::VariantPreview>),
    Contract(Box<qt_novel::ContractReview>, bool),
    Compared(String, Box<qt_novel::RouteConvergence>),
    Discovery(String),
    History(History),
    Source(qt_novel::story_context::Source),
    Opened(Journey),
    Names(Vec<String>),
    Saved(String),
    Exported(String),
    Prepared(Review),
    Advice(String),
    Findings(findings::Findings),
    Decided(Option<std::path::PathBuf>),
}

impl Request {
    fn prepare(self, root: &Path, story_context: bool) -> Result<Response> {
        match self {
            Self::Arrival(action) => Ok(Response::Arrival(Arc::new(action.run(root)?))),
            Self::Threads(reader, route, change) => {
                let board = match change {
                    Some((board, action)) => {
                        anyhow::ensure!(
                            !board.includes_decisions() || story_context,
                            "Story Context unavailable. Reload threads."
                        );
                        reader.save_thread(root, &route, &board, action)?
                    }
                    None if story_context => reader.story_threads_with_decisions(root, &route)?,
                    None => reader.story_threads(root, &route)?,
                };
                Ok(Response::Threads(Arc::new(board)))
            }
            Self::ReaderTurn(reader, route) => Ok(Response::Turn(Arc::new(
                reader.prepare_model_turn(root, &route)?,
            ))),
            Self::SendTurn(..) => anyhow::bail!("Reader requests require explicit dispatch."),
            Self::Playtest(reader, limit) => Ok(Response::Playtest(Box::new(
                reader.play_report(root, limit)?,
            ))),
            Self::PreviewFact(reader, route, draft, reveals, additional) => {
                let preview = match reveals {
                    Some(reveals) => reader
                        .preview_fact_with_conditions(root, &route, *draft, reveals, additional)?,
                    None => reader.preview_passage_fact(root, &route, *draft, additional)?,
                };
                Ok(Response::Fact(Arc::new(preview)))
            }
            Self::ApproveFact(reader, ticket) => {
                reader.approve_fact(root, &ticket)?;
                Ok(Response::ApprovedFact)
            }
            Self::PreviewVariant(reader, route, name, draft) => Ok(Response::Variant(Arc::new(
                reader.preview_variant(root, &route, &name, draft)?,
            ))),
            Self::ApproveVariant(reader, route, ticket) => Ok(Response::Opened(
                Journey::from_reader(reader.approve_variant(root, &ticket)?, route),
            )),
            Self::RemoveVariant(reader, route) => Ok(Response::Opened(Journey::from_reader(
                reader.remove_variant(root, &route)?,
                route,
            ))),
            Self::Contract(reader, route) => Ok(Response::Contract(
                Box::new(reader.passage_contract(root, &route)?),
                false,
            )),
            Self::SaveContract(reader, route, pin, draft) => Ok(Response::Contract(
                Box::new(reader.save_passage_contract(root, &route, &pin, draft.map(|d| *d))?),
                true,
            )),
            Self::Discovery(route, who) => Ok(Response::Discovery(match who {
                Some(viewpoint) => route.compare(root, &viewpoint)?,
                None => route.author_report(root)?,
            })),
            Self::CompareMemory(reader, route, name) => {
                let report = reader.convergence_with_ledger(root, &route, &name)?;
                Ok(Response::Compared(name, Box::new(report)))
            }
            Self::Compare(reader, route, name, who) => {
                let report = reader.convergence(root, &route, &name, &who)?;
                Ok(Response::Compared(name, Box::new(report)))
            }
            Self::History(reader, route) => Ok(Response::History(History::load(&reader, &route)?)),
            Self::Source(reader, id) => Ok(Response::Source(reader.verified_source(root, &id)?)),
            Self::Open(name) => Ok(Response::Opened(Journey::open(root, name.as_deref())?)),
            Self::List => Ok(Response::Names(ReadingRoute::names(root)?)),
            Self::Save(route, name) => {
                route.save(root, &name)?;
                Ok(Response::Saved(name.trim().into()))
            }
            Self::ExportRoute(route, destination) => {
                let path = super::publishing::project_path(root, &destination)?;
                qt_novel::export_route_markdown(root, &route, &path)?;
                Ok(Response::Exported(format!(
                    "Exported route to {}",
                    destination.trim()
                )))
            }
            Self::View(route, who) => {
                let shown = route.viewpoint(root, &who)?;
                let prompt = route.continuity_review_prompt(root, &who, &shown)?;
                Ok(Response::Prepared(Review::Evidence {
                    route,
                    who,
                    shown,
                    question: None,
                    prompt,
                }))
            }
            Self::Question(route, who, shown, text) => {
                let prompt = route.assistant_prompt(root, &who, &shown, &text)?;
                Ok(Response::Prepared(Review::Evidence {
                    route,
                    who,
                    shown,
                    question: Some(text),
                    prompt,
                }))
            }
            Self::Prose(reader, route, mode, styled) => Ok(Response::Prepared(Review::Prose(
                reader.prepare_scoped_review(root, &route, mode, styled)?,
            ))),
            Self::Decide(item, decision) => qt_novel::with_book_lock(root, |root| {
                let path = if matches!(decision, qt_novel::ReviewDecision::Replace) {
                    Some(
                        qt_novel::Book::load(root)?
                            .scenes
                            .iter()
                            .find(|scene| scene.id == item.scene())
                            .context("The scene is no longer in the manuscript.")?
                            .path(),
                    )
                } else {
                    None
                };
                item.approve(root, decision)?;
                Ok(Response::Decided(path))
            }),
            Self::Send(..) => anyhow::bail!("Review requests require explicit dispatch."),
        }
    }
}

#[derive(Default)]
pub(super) struct Preview {
    journey: Option<Journey>,
    visit: Option<History>,
    arrival: arrival::Panel,
    arrival_request: bool,
    threads: threads::Panel,
    thread_request: bool,
    model_reader: model_reader::Panel,
    reader_request: bool,
    playtest: playtest::Panel,
    playtest_request: bool,
    comparison: compare::Comparison,
    contract: Option<contract::Editor>,
    contract_request: bool,
    variant: Option<variant::Editor>,
    variant_request: bool,
    fact: Option<fact::Editor>,
    fact_request: bool,
    checkpoint: String,
    route_destination: String,
    names: Vec<String>,
    character: String,
    question: String,
    mode: Option<ReviewMode>,
    styled: bool,
    review: Option<Review>,
    advice: String,
    findings: findings::Findings,
    notice: String,
    pending: Option<async_channel::Receiver<Result<Response>>>,
}

impl Preview {
    fn clear_review(&mut self) {
        self.question.clear();
        self.review = None;
        self.advice.clear();
        self.findings = Default::default();
        self.notice.clear();
    }

    fn poll(&mut self, ui: &mut egui::Ui, files: &mut Files) -> bool {
        let Some(rx) = &self.pending else { return true };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => {
                ui.spinner();
                return false;
            }
            Err(async_channel::TryRecvError::Closed) => {
                Err(anyhow::anyhow!("Reader worker stopped."))
            }
        };
        self.pending = None;
        self.notice.clear();
        match result {
            Ok(Response::Arrival(review)) => {
                self.arrival.show(review);
                self.comparison.clear();
            }
            Ok(Response::Threads(board)) => self.threads.show(board),
            Ok(Response::Turn(turn)) => self.model_reader.turn = Some(turn),
            Ok(Response::Reaction(reaction)) => self.model_reader.record(*reaction),
            Ok(Response::Playtest(runs)) => self.playtest.show(runs),
            Ok(Response::Fact(ticket)) => {
                if let Some(edit) = &mut self.fact {
                    edit.ticket = Some(ticket);
                }
            }
            Ok(Response::ApprovedFact) => {
                self.fact = None;
                self.comparison.clear();
                self.clear_review();
                self.notice = "Route fact approved. Reload an open story bible to see it.".into();
            }
            Ok(Response::Variant(ticket)) => {
                if let Some(editor) = &mut self.variant {
                    editor.show(ticket);
                }
            }
            Ok(Response::Source(source)) => files.load_checked(source.path, Some(source.revision)),
            Ok(Response::Discovery(text)) => self.comparison.show_discovery(text),
            Ok(Response::Compared(name, report)) => self.comparison.show(name, report),
            Ok(Response::Contract(review, changed)) => {
                if changed {
                    self.playtest = Default::default();
                }
                self.contract = Some(contract::Editor::new(review));
                self.comparison.clear();
            }
            Ok(Response::History(detail)) => self.visit = Some(detail),
            Ok(Response::Opened(journey)) => {
                self.arrival = Default::default();
                self.threads = Default::default();
                self.model_reader = Default::default();
                self.playtest = Default::default();
                self.visit = None;
                self.contract = None;
                self.variant = None;
                self.comparison.clear();
                self.clear_review();
                files.reader_arrival(journey.reader.clone(), &journey.route, &journey.lifetime);
                self.journey = Some(journey);
            }
            Ok(Response::Names(names)) => {
                if names.is_empty() {
                    self.notice = "No saved routes.".into();
                }
                self.names = names;
            }
            Ok(Response::Saved(name)) => {
                self.notice = format!("Saved route · {name}");
                self.names.push(name);
                self.checkpoint.clear();
            }
            Ok(Response::Exported(message)) => self.notice = message,
            Ok(Response::Prepared(review)) => {
                self.clear_review();
                if let Review::Evidence {
                    question: Some(text),
                    ..
                } = &review
                {
                    self.question.clone_from(text);
                }
                self.review = Some(review);
            }
            Ok(Response::Findings(items)) => self.findings = items,
            Ok(Response::Decided(replaced)) => {
                self.clear_review();
                self.comparison.clear();
                self.visit = None;
                if let Some(path) = replaced {
                    files.refresh_if_open(path);
                    self.journey = None;
                    self.notice = "Passage replaced. The previous draft is in Versions. Start preview to read the new draft.".into();
                } else {
                    files.refresh_if_open("story/notes.json".into());
                    self.notice =
                        "Proposal queued. Review it separately in the story bible.".into();
                }
            }
            Ok(Response::Advice(text)) => self.advice = text,
            Err(err) => self.notice = format!("{err:#}"),
        }
        true
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        conversation: &Conversation,
    ) {
        if !self.poll(ui, files) {
            // Preserve the scroll extent while waiting for a provider.
            ui.disable();
        }
        let mut request = None;
        let author = binding.as_ref().is_some_and(|b| {
            b.has_action(ActionKind::Preview) && b.has_action(ActionKind::Branches)
        });
        if !author {
            self.model_reader = Default::default();
            self.playtest = Default::default();
            self.variant = None;
            self.contract = None;
            self.comparison.clear();
        }
        let can_record = author
            && binding
                .as_ref()
                .is_some_and(|b| b.has_action(ActionKind::StoryBible));
        let can_inspect_memory = can_record
            && binding
                .as_ref()
                .is_some_and(|b| b.has_action(ActionKind::StoryContext));
        if !can_inspect_memory {
            self.arrival = Default::default();
        }
        if !can_inspect_memory && self.comparison.includes_memory() {
            self.comparison.clear();
        }
        if !can_record || (self.threads.includes_decisions() && !can_inspect_memory) {
            self.threads = Default::default();
        }
        if !can_record {
            self.fact = None;
            self.comparison.clear();
            if matches!(self.review, Some(Review::Evidence { .. })) {
                self.clear_review();
            }
        }
        let editing = self.arrival.editing()
            || self.threads.editing()
            || self.fact.is_some()
            || self.variant.is_some()
            || self.contract.as_ref().is_some_and(contract::Editor::dirty);
        ui.weak(if editing {
            "Finish author edits before changing paths."
        } else {
            "Preview uses saved prose. Restart to load changes."
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !editing,
                    egui::Button::new(if self.journey.is_some() {
                        "Restart preview"
                    } else {
                        "Start preview"
                    }),
                )
                .clicked()
            {
                request = Some(Request::Open(None));
            }
            if ui.button("List routes").clicked() {
                request = Some(Request::List);
            }
        });
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        for name in &self.names {
            if ui
                .add_enabled(
                    !editing,
                    egui::Button::new(format!("Resume · {name}")).small(),
                )
                .clicked()
            {
                request = Some(Request::Open(Some(name.clone())));
            }
        }
        if let Some(journey) = &mut self.journey {
            ui.separator();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !editing && journey.route.len_steps() > 0,
                        egui::Button::new("Back"),
                    )
                    .clicked()
                {
                    journey.route.back();
                    changed = true;
                }
                ui.weak(format!("Visit {}", journey.route.len_steps() + 1));
                if ui.link("Open source").clicked() {
                    request = Some(Request::Source(
                        journey.reader.clone(),
                        journey.route.current().to_owned(),
                    ));
                }
            });
            match &journey.page {
                ReaderPage::Scene {
                    title,
                    markdown,
                    choices,
                    blocked,
                    ending,
                    dead_end,
                    ..
                } => {
                    ui.strong(title);
                    egui::ScrollArea::vertical()
                        .id_salt(("prose", &journey.route.current(), journey.route.len_steps()))
                        .max_height(280.)
                        .show(ui, |ui| {
                            ui.label(markdown);
                        });
                    match &journey.inventory {
                        Ok(items) if !items.is_empty() => {
                            egui::ScrollArea::vertical()
                                .id_salt(("carrying", journey.route.len_steps()))
                                .max_height(84.)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.strong("Carrying");
                                        for name in items.values() {
                                            ui.label(name);
                                        }
                                    });
                                });
                        }
                        Err(_) => {
                            ui.weak("Inventory unavailable. Restart preview to check this path.");
                        }
                        _ => {}
                    }
                    for choice in choices {
                        if ui
                            .add_enabled(!editing, egui::Button::new(&choice.label))
                            .clicked()
                        {
                            journey.route.follow(choice);
                            changed = true;
                        }
                    }
                    if *ending {
                        ui.weak("End of route");
                    }
                    if *dead_end {
                        ui.weak("No onward choices. Check Branches.");
                    }
                    if *blocked > 0 {
                        let noun = if *blocked == 1 { "choice" } else { "choices" };
                        ui.weak(format!("{blocked} {noun} unavailable on this route"));
                    }
                }
                ReaderPage::MissingScene { id } => {
                    ui.label(format!("Missing scene · {id}"));
                }
                ReaderPage::MissingEntry => {
                    ui.label("No entry scene.");
                }
            }
            if changed {
                self.arrival = Default::default();
                self.threads = Default::default();
                self.model_reader = Default::default();
                self.contract = None;
                self.variant = None;
                self.visit = None;
                self.comparison.clear();
                (journey.page, journey.inventory) =
                    journey.reader.route_page_with_inventory(&journey.route);
                journey.lifetime = Arc::new(());
                files.reader_arrival(journey.reader.clone(), &journey.route, &journey.lifetime);
                self.clear_review();
                ui.ctx().request_repaint();
                return;
            }
            if let Some(history) = &mut self.visit {
                history.ui(ui);
                if ui.small_button("Hide visit history").clicked() {
                    self.visit = None;
                }
            } else if ui
                .button("Visit history")
                .on_hover_text("Inspect choices and changes without moving the reader.")
                .clicked()
            {
                request = Some(Request::History(
                    journey.reader.clone(),
                    journey.route.clone(),
                ));
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.checkpoint)
                        .desired_width(124.)
                        .hint_text("Route name"),
                );
                if ui.button("Save route").clicked() {
                    request = Some(Request::Save(
                        journey.route.clone(),
                        self.checkpoint.clone(),
                    ));
                }
            });
            if author && journey.route.is_branching() {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.route_destination)
                        .desired_width(140.).hint_text("route.md"));
                    if ui.button("Export this route").on_hover_text("Export through the current scene to a new project-relative Markdown file.").clicked() {
                        let destination = if self.route_destination.trim().is_empty() {
                            "route.md".into()
                        } else {
                            self.route_destination.clone()
                        };
                        request = Some(Request::ExportRoute(journey.route.clone(), destination));
                    }
                });
            }
            if author
                && let Some(action) = self.playtest.ui(
                    ui,
                    &journey.reader,
                    if self.playtest_request {
                        &self.notice
                    } else {
                        ""
                    },
                )
            {
                request = Some(action);
            }
            if author
                && let Some(action) = self.model_reader.ui(
                    ui,
                    journey,
                    conversation,
                    if self.reader_request {
                        &self.notice
                    } else {
                        ""
                    },
                )
            {
                request = Some(action);
            }
            if can_record
                && (!editing || self.threads.editing())
                && let Some(action) = self.threads.ui(
                    ui,
                    journey,
                    if self.thread_request {
                        &self.notice
                    } else {
                        ""
                    },
                )
            {
                request = Some(action);
            }
            if can_inspect_memory
                && journey.route.is_branching()
                && (!editing || self.arrival.editing())
                && let Some(action) = self.arrival.ui(
                    ui,
                    journey,
                    if self.arrival_request {
                        &self.notice
                    } else {
                        ""
                    },
                )
            {
                request = Some(action);
            }
            if can_record
                && !self.arrival.editing()
                && !self.threads.editing()
                && journey.route.is_branching()
                && self.variant.is_none()
                && !self.contract.as_ref().is_some_and(contract::Editor::dirty)
                && let Some(action) = fact::panel(
                    ui,
                    journey,
                    &mut self.fact,
                    if self.fact_request { &self.notice } else { "" },
                )
            {
                request = Some(action);
            }
            if author && self.fact.is_none() && !self.threads.editing() && !self.arrival.editing() {
                if self.variant.is_none() {
                    ui.collapsing("Passage contract · author", |ui| {
                        if let Some(editor) = &mut self.contract {
                            if let Some(action) = editor.ui(ui, journey) {
                                request = Some(action);
                            }
                        } else if ui.button("Load passage contract").clicked() {
                            request = Some(Request::Contract(
                                journey.reader.clone(),
                                journey.route.clone(),
                            ));
                        }
                        if self.contract_request && !self.notice.is_empty() {
                            ui.colored_label(ui.visuals().warn_fg_color, &self.notice);
                        }
                    });
                }
                if journey.route.is_branching()
                    && !self.contract.as_ref().is_some_and(contract::Editor::dirty)
                    && let Some(action) = variant::panel(
                        ui,
                        journey,
                        &mut self.variant,
                        &self.names,
                        if self.variant_request {
                            &self.notice
                        } else {
                            ""
                        },
                    )
                {
                    request = Some(action);
                }
                if can_record
                    && journey.route.is_branching()
                    && let Some(action) =
                        self.comparison
                            .ui(ui, journey, &self.names, can_inspect_memory)
                {
                    request = Some(action);
                }
            }
            let can_style = files.has_writer_style();
            if !can_style && (self.mode == Some(ReviewMode::Style) || self.styled) {
                self.mode = Some(ReviewMode::Branch);
                self.styled = false;
                self.review = None;
                self.advice.clear();
                self.findings = Default::default();
            }
            ui.collapsing("Viewpoint and review", |ui| {
                if can_record {
                    ui.weak("Reader discoveries or a character’s knowledge along this path.");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.character)
                                .hint_text("Reader by default, or @character"),
                        )
                        .changed()
                    {
                        self.review = None;
                        self.question.clear();
                        self.advice.clear();
                        self.findings = Default::default();
                    }
                    if ui.button("Show viewpoint").clicked() {
                        let who = if self.character.trim().is_empty() {
                            Viewpoint::Reader
                        } else {
                            Viewpoint::Character(self.character.trim().into())
                        };
                        request = Some(Request::View(journey.route.clone(), who));
                    }
                    ui.separator();
                }
                ui.label("Review visited prose");
                ui.horizontal_wrapped(|ui| {
                    let mode = self.mode.get_or_insert(ReviewMode::Branch);
                    egui::ComboBox::from_id_salt("review-mode")
                        .height(320.)
                        .selected_text(mode.name())
                        .show_ui(ui, |ui| {
                            for option in ReviewMode::ALL {
                                if option == ReviewMode::Style && !can_style {
                                    continue;
                                }
                                if ui.selectable_value(mode, option, option.name()).changed() {
                                    self.styled = false;
                                    self.review = None;
                                    self.advice.clear();
                                    self.findings = Default::default();
                                }
                            }
                        });
                    if mode.supports_writer_style() && can_style {
                        if ui.checkbox(&mut self.styled, "Use Writer Style").changed() {
                            self.review = None;
                            self.advice.clear();
                            self.findings = Default::default();
                        }
                    } else {
                        self.styled = false;
                    }
                    if ui.button("Preview request").clicked() {
                        request = Some(Request::Prose(
                            journey.reader.clone(),
                            journey.route.clone(),
                            *mode,
                            self.styled,
                        ));
                    }
                });
                if let Some(review) = &self.review {
                    ui.separator();
                    let mut asking = false;
                    match review {
                        Review::Prose(review) => {
                            if let Some(local) = review.local_style() {
                                ui.collapsing("Local measurements · private", |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("route_metrics")
                                        .min_scrolled_height(180.)
                                        .max_height(220.)
                                        .show(ui, |ui| {
                                            ui.label(local);
                                        });
                                });
                            }
                            ui.label(review.preview());
                        }
                        Review::Evidence { route, who, shown, question, .. } => {
                            ui.label(shown);
                            if ui.add(egui::TextEdit::singleline(&mut self.question)
                                .hint_text("Ask about this viewpoint")
                                .desired_width(f32::INFINITY)).changed() {
                                self.advice.clear();
                                self.findings = Default::default();
                            }
                            let text = self.question.trim();
                            asking = question.is_some();
                            if !text.is_empty() && question.as_deref() != Some(text) {
                                if ui.button("Preview question").clicked() {
                                    request = Some(Request::Question(route.clone(), who.clone(), shown.clone(), text.to_owned()));
                                }
                                return;
                            }
                            if asking && text.is_empty() {
                                ui.weak("Show viewpoint again to review continuity.");
                                return;
                            }
                        }
                    }
                    ui.collapsing("Exact provider request", |ui| {
                        ui.label(review.system());
                        ui.label(review.prompt());
                    });
                    ui.weak("One isolated request with no tools or chat history.");
                    if let Some(model) = conversation.model() {
                        if ui
                            .button(format!("Send {} to {} · {}", if asking { "question" } else { "review" }, model.provider, model.id))
                            .clicked()
                        {
                            request = Some(Request::Send(review.clone(), model));
                        }
                    } else {
                        ui.weak("Choose a model to send a review.");
                    }
                    if !self.notice.is_empty() && self.pending.is_none() {
                        ui.weak(&self.notice);
                    }
                    if let Some(decision) = self.findings.ui(ui, can_record && !editing, author && files.has_versions() && !editing) {
                        request = Some(decision);
                    }
                    if !self.advice.is_empty() {
                        ui.weak(if asking { "Answer · check the claims and citations against the report." } else { "Model suggestion · quotes checked against this route. Interpretations need your review." });
                        ui.label(&self.advice);
                    }
                }
            });
        }
        let Some(request) = request else { return };
        self.arrival_request = matches!(request, Request::Arrival(..));
        let thread_request = matches!(request, Request::Threads(..));
        self.thread_request = thread_request;
        self.reader_request = matches!(request, Request::ReaderTurn(..) | Request::SendTurn(..));
        self.playtest_request = matches!(request, Request::Playtest(..));
        let fact_request = matches!(request, Request::PreviewFact(..) | Request::ApproveFact(..));
        self.fact_request = fact_request;
        let variant_request = matches!(
            request,
            Request::PreviewVariant(..) | Request::ApproveVariant(..) | Request::RemoveVariant(..)
        );
        self.variant_request =
            variant_request || (self.variant.is_some() && matches!(request, Request::List));
        self.contract_request =
            matches!(request, Request::Contract(..) | Request::SaveContract(..));
        let Some(reservation) = files.reserve_version() else {
            self.notice = "Save open edits and wait for pending changes first.".into();
            return;
        };
        if matches!(request, Request::Open(_) | Request::List) {
            self.comparison.clear();
        }
        if matches!(request, Request::View(..) | Request::Prose(..)) {
            self.clear_review();
        }
        self.notice.clear();
        if matches!(request, Request::Send(..)) {
            self.advice.clear();
            self.findings = Default::default();
        }
        let styled = matches!(
            &request,
            Request::Prose(_, _, ReviewMode::Style, _) | Request::Prose(_, _, _, true)
        ) || matches!(&request, Request::Send(Review::Prose(r),_) if r.uses_writer_style() || r.mode()==ReviewMode::Style);
        let styled = styled
            || (matches!(request, Request::Decide(..))
                && matches!(&self.review, Some(Review::Prose(r)) if r.uses_writer_style() || r.mode()==ReviewMode::Style));
        let viewpoint = matches!(
            &request,
            Request::View(..)
                | Request::Question(..)
                | Request::Compare(..)
                | Request::CompareMemory(..)
                | Request::Arrival(..)
                | Request::Discovery(..)
                | Request::Send(Review::Evidence { .. }, _)
        );
        let check = authorize(engine, binding, ActionKind::Preview);
        let finish_check = authorize(engine, binding, ActionKind::Preview);
        let root = engine.cwd().to_owned();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        let conversation = conversation.clone();

        engine.spawn(async move {
            // Reader manages its own snapshot leases, including a separate
            // exclusive lock for checkpoints. Never nest a host book lock.
            let review_root = root.clone();
            let job = tokio::task::spawn_blocking(move || -> Result<_> {
                let _reservation = reservation;
                let _lease = check().map_err(anyhow::Error::msg)?;
                if viewpoint {
                    _lease.require(ActionKind::Branches)?;
                    _lease.require(ActionKind::StoryBible)?;
                }
                if matches!(request, Request::CompareMemory(..) | Request::Arrival(..)) {
                    _lease.require(ActionKind::StoryContext)?;
                }
                if let Request::Decide(_, decision) = &request {
                    _lease.require(ActionKind::Branches)?;
                    _lease.require(match decision {
                        qt_novel::ReviewDecision::Replace => ActionKind::Versions,
                        _ => ActionKind::StoryBible,
                    })?;
                }
                if matches!(request, Request::ExportRoute(..)) {
                    _lease.require(ActionKind::Publishing)?;
                    _lease.require(ActionKind::Branches)?;
                }
                if fact_request || thread_request {
                    _lease.require(ActionKind::StoryBible)?;
                }
                if fact_request
                    || thread_request
                    || variant_request
                    || matches!(
                        request,
                        Request::Contract(..)
                            | Request::SaveContract(..)
                            | Request::Compare(..)
                            | Request::Playtest(..)
                            | Request::ReaderTurn(..)
                            | Request::SendTurn(..)
                    )
                {
                    _lease.require(ActionKind::Branches)?;
                }
                if styled {
                    _lease.require(ActionKind::WriterStyle)?;
                }
                if let Request::SendTurn(turn, model) = request {
                    turn.verify(&root)?;
                    let result = conversation.isolated_completion_for(
                        Some(&model),
                        qt_novel::MODEL_READER_SYSTEM,
                        turn.prompt().to_owned(),
                    )?;
                    Ok(Dispatch::Reader(turn, result))
                } else if let Request::Send(review, model) = request {
                    review.verify(&root)?;

                    let result = conversation.isolated_completion_for(
                        Some(&model),
                        review.system(),
                        review.prompt().to_owned(),
                    )?;
                    Ok(Dispatch::Review(review, result))
                } else {
                    Ok(Dispatch::Local(request.prepare(
                        &root,
                        thread_request && _lease.require(ActionKind::StoryContext).is_ok(),
                    )?))
                }
            });
            let result = async {
                match job.await?? {
                    Dispatch::Local(output) => Ok(output),
                    Dispatch::Reader(turn, reply) => {
                        let reply = reply.await??;
                        tokio::task::spawn_blocking(move || {
                            let lease = finish_check().map_err(anyhow::Error::msg)?;
                            lease.require(ActionKind::Branches)?;
                            Ok(Response::Reaction(Box::new(
                                turn.accept(&review_root, &reply)?,
                            )))
                        })
                        .await?
                    }
                    Dispatch::Review(review, reply) => {
                        // No leases survive a network wait. Revalidate both the
                        // current grant and the evidence before accepting advice.
                        let reply = reply.await??;
                        tokio::task::spawn_blocking(move || {
                            let _lease = finish_check().map_err(anyhow::Error::msg)?;
                            if viewpoint {
                                _lease.require(ActionKind::Branches)?;
                                _lease.require(ActionKind::StoryBible)?;
                            }
                            if styled {
                                _lease.require(ActionKind::WriterStyle)?;
                            }
                            review.verify(&review_root)?;
                            review.findings(&reply)
                        })
                        .await?
                    }
                }
            }
            .await;
            let _ = tx.send(result).await;
        });
    }
}
