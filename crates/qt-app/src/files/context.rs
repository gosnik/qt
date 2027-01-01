//! Novelist's explicit, isolated writing request.
mod impact;
mod routes;
use super::*;
use anyhow::{Context as _, Result, ensure};
use qt_core::{Conversation, ModelRef};
use qt_novel::story_context::{
    ActiveRoute, EVIDENCE_SYSTEM, EditorialNote, Expansion, Options, Preview, Request, SYSTEM,
    Source, Task,
};
use qt_novel::story_ledger::Audience;
use qt_novel::writer_profile::digest;
use qt_runtime::qt_extensions::workbench::{
    UiLease,
    script::{Surface, SurfaceKind},
};
use qt_runtime::{
    Runtime,
    novel::{StoryModel, StorySpace},
};

#[derive(Clone, PartialEq)]
struct Target {
    path: PathBuf,
    manuscript: Option<Arc<qt_novel::Book>>,
    session: Revision,
    revision: Revision,
    span: Option<[usize; 2]>,
    model: ModelRef,
    window: usize,
    output: usize,
    options: Options,
    local: Option<StoryModel>,
}
impl Target {
    fn capture(
        files: &Files,
        chat: &Conversation,
        options: &Options,
        runtime: &Runtime,
    ) -> Result<Self> {
        let doc = files
            .active()
            .filter(|d| is_markdown(d.path()))
            .context("Open a Markdown file first.")?;
        ensure!(
            !doc.conflict(),
            "Resolve the file conflict before preparing context."
        );
        let model = chat.model().context("Choose a model first.")?;
        let window = chat
            .context_window()
            .context("Choose a model with a known context window.")? as usize;
        let (window, output) = runtime.isolated_limits(&model, window);
        let span = files
            .atlas_selection()
            .filter(|s| s[0] != s[1])
            .map(|mut s| {
                s.sort();
                s
            });
        Ok(Self {
            path: doc.path().to_owned(),
            manuscript: if options.task == Task::Extract {
                files.novel.clone()
            } else {
                None
            },
            session: doc.session(),
            revision: doc.revision(),
            span,
            model,
            window,
            output,
            options: options.clone(),
            local: if options.semantic {
                Some(runtime.story_model().context("Configure memory.retrieval.denseEnabled and embeddingModel with a local llama model, or turn off semantic search.")?)
            } else {
                None
            },
        })
    }
    fn request(&self, files: &Files) -> Result<Request> {
        let doc = files
            .active()
            .context("Open the reviewed document again.")?;
        ensure!(
            doc.path() == self.path
                && doc.session() == self.session
                && doc.revision() == self.revision
                && !doc.conflict(),
            "Draft changed. Review the passage again."
        );
        let prose = match self.span {
            Some(span) => files
                .excerpt_at(span)
                .context("Select the working passage again.")?,
            None => doc.text(),
        };
        ensure!(prose.len() <= 128 * 1024, "Choose a shorter passage.");
        Ok(Request {
            path: self.path.clone(),
            span: self.span,
            options: self.options.clone(),
            prose: prose.to_owned(),
            context_window: self.window,
            output_reserve: self.output,
        })
    }
}
fn check_context_grants(
    lease: &qt_runtime::qt_extensions::workbench::UiLease,
    options: &Options,
) -> Result<()> {
    if options.has_route() {
        lease.require(ActionKind::Preview)?;
        lease.require(ActionKind::Branches)?;
        if options.facts
            || options.task == Task::Plan
            || matches!(options.audience, Audience::Character(_))
        {
            lease.require(ActionKind::StoryBible)?;
        }
    } else if options.facts && matches!(options.audience, Audience::Reader | Audience::Character(_))
    {
        lease.require(ActionKind::StoryBible)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum NoteAction {
    Reveal,
    Curate,
    Keep,
    Dismiss,
}

enum Operation {
    Locate(usize, NoteAction),
    Preview,
    SavePreview,
    Reopen,
    Expand(Expansion),
    RemovePlanning(usize),
    CheckEvidence,
    Approve,
}
struct Proposal {
    reason: String,
    preview: Box<Preview>,
    local_tokens: Option<usize>,
}
enum Response {
    Saved,
    Reopened(Box<Preview>, Option<usize>),
    Checked(Option<Proposal>),
    Prepared(Box<Preview>, Option<Box<StorySpace>>, bool, Option<usize>),
    Reply(
        String,
        Vec<EditorialNote>,
        Box<Preview>,
        Option<Box<StorySpace>>,
        Option<usize>,
    ),
    Located(
        usize,
        NoteAction,
        std::sync::Weak<UiLease>,
        Option<Arc<qt_novel::story_ledger::Review>>,
    ),
}
#[derive(Default)]
enum Availability {
    #[default]
    Check,
    Checking(Receiver<Result<(), String>>),
    Ready,
    Unavailable(String),
}
#[derive(Default)]
pub(super) struct ContextWindow {
    availability: Availability,
    last_frame: Option<u64>,
    open: bool,
    options: Options,
    routes: routes::Picker,
    impact: impact::Panel,
    arrival: Option<ActiveRoute>,
    target: Option<Target>,
    preview: Option<Preview>,
    local_tokens: Option<usize>,
    proposal: Option<Proposal>,
    space: Option<Box<StorySpace>>,
    pending: Option<Receiver<Result<Response>>>,
    notice: String,
    reply: String,
    notes: Vec<EditorialNote>,
    decisions: Vec<Option<NoteAction>>,
    located: Option<[usize; 2]>,
    chosen: BTreeSet<String>,
    planning_index: usize,
    source: Option<Source>,
    library: super::library::LibraryEditor,
    ledger: super::ledger::LedgerPanel,
}
impl Files {
    pub(crate) fn reader_arrival(
        &mut self,
        reader: std::sync::Arc<qt_novel::Reader>,
        route: &qt_novel::ReadingRoute,
        lifetime: &std::sync::Arc<()>,
    ) {
        let ctx = &mut self.context;
        ctx.arrival = route
            .is_branching()
            .then(|| ActiveRoute::new(self.engine.cwd(), reader, route.clone(), lifetime));
        if ctx.options.active.is_some() {
            ctx.clear();
            ctx.pending = None;
            ctx.options.active = None;
            ctx.options.shared_with = None;
            ctx.options.facts = false;
            ctx.options.excluded.clear();
            ctx.options.query.clear();
            ctx.notice =
                "Reader moved. Open its current scene or select a saved route, then preview again."
                    .into();
        }
    }

    pub fn story_button(&mut self, ui: &mut egui::Ui) {
        if let Some(tool) = self.tool(ActionKind::StoryContext)
            && ui.button(&tool.title).clicked()
        {
            self.check_story_context();
            self.context.open = true;
        }
    }
    pub fn check_story_context(&mut self) {
        self.context.availability = Availability::Check;
    }
    pub fn take_story_dock_request(&mut self, surfaces: &[Surface]) -> bool {
        surfaces.iter().any(|s| s.kind == SurfaceKind::StoryMemory)
            && std::mem::take(&mut self.context.open)
    }
    pub fn story_panel(&mut self, ui: &mut egui::Ui, chat: &Conversation, runtime: &Runtime) {
        if self.tool(ActionKind::StoryContext).is_none() {
            ui.label("Story Memory needs an active story context action.");
            return;
        }
        let mut window = std::mem::take(&mut self.context);
        egui::ScrollArea::vertical()
            .id_salt("story-memory")
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().text_edit_width = (ui.available_width() - 12.).clamp(60., 280.);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                window.ui(ui, self, chat, runtime);
            });
        self.context = window;
    }

    // Pinned packages predating the dock contribution keep their window.
    // Poll navigation even if opening the source moved focus into another tab.
    pub fn story_window(&mut self, ctx: &egui::Context, chat: &Conversation, runtime: &Runtime) {
        if !self.context.open && self.context.source.is_none() {
            return;
        }
        let mut window = std::mem::take(&mut self.context);
        let mut open = window.open;
        if open {
            egui::Window::new("Story context")
                .id(egui::Id::new(("story-context", &self.root)))
                .default_width(560.)
                .default_height(625.)
                .open(&mut open)
                .vscroll(true)
                .show(ctx, |ui| window.ui(ui, self, chat, runtime));
        }
        if let Some(source) = &window.source
            && !self.revisiting(&source.path)
        {
            if self.active().is_some_and(|doc| {
                doc.path() == source.path
                    && !doc.conflict()
                    && digest(doc.text()) == source.revision
            }) {
                if let Some(span) = source.span {
                    self.restore_atlas_selection(span);
                }
                open = false;
            } else {
                window.notice = "Source changed. Prepare a new preview.".into();
            }
            window.source = None;
        }
        window.open = open;
        self.context = window;
    }
}
impl ContextWindow {
    // Keep sibling suggestions available after jumping. A manual selection,
    // edit, document change or model change still invalidates the review.
    fn current_target(
        &self,
        files: &Files,
        chat: &Conversation,
        runtime: &Runtime,
    ) -> Result<Target> {
        let mut actual = Target::capture(files, chat, &self.options, runtime)?;
        if self.located.is_some()
            && self.located == actual.span
            && let Some(original) = &self.target
        {
            actual.span = original.span;
        }
        Ok(actual)
    }

    fn clear(&mut self) {
        self.target = None;
        self.preview = None;
        self.local_tokens = None;
        self.proposal = None;
        self.space = None;
        self.reply.clear();
        self.notes.clear();
        self.decisions.clear();
        self.located = None;
        self.chosen.clear();
    }
    fn start(
        &mut self,
        files: &Files,
        chat: &Conversation,
        target: Target,
        operation: Operation,
        runtime: &Runtime,
    ) {
        let mut request = match target.request(files) {
            Ok(r) => r,
            Err(e) => {
                self.notice = e.to_string();
                return;
            }
        };
        let Some(doc) = files.active() else { return };
        let working = doc.revision_marker();
        let documents: Vec<_> = files
            .documents
            .iter()
            .map(|d| {
                (
                    d.path().to_owned(),
                    d.dirty() || d.saving() || d.conflict(),
                    d.revision_marker(),
                )
            })
            .collect();
        let active = request.options.active.clone();
        let marker = move |shown: &Preview| {
            active.as_ref().is_none_or(ActiveRoute::is_live)
                && working.strong_count() > 0
                && documents.iter().all(|(path, dirty, valid)| {
                    !shown.depends_on(path) || (!dirty && valid.strong_count() > 0)
                })
        };
        let model = target.model.clone();
        let locate = if let Operation::Locate(index, action) = &operation {
            Some((*index, *action))
        } else {
            None
        };
        let curation = if matches!(locate, Some((_, NoteAction::Curate))) {
            if doc.dirty() || doc.saving() || doc.conflict() || !self.ledger.can_curate() {
                self.notice = "Save the scene and finish the current memory review first.".into();
                return;
            }
            Some((target.manuscript.clone(), digest(doc.text())))
        } else {
            None
        };
        let saving = matches!(operation, Operation::SavePreview);
        let reopening = matches!(operation, Operation::Reopen);
        let checking = matches!(operation, Operation::CheckEvidence);
        let approve = matches!(operation, Operation::Approve);
        let expanding = matches!(operation, Operation::Expand(_));
        let reviewed = !matches!(operation, Operation::Preview | Operation::Reopen);
        let expected = if reviewed { self.preview.clone() } else { None };
        if reviewed && expected.is_none() {
            return;
        }
        let local = target.local.clone();
        let runtime = runtime.clone();
        request.options.ranking = if reviewed {
            expected.as_ref().and_then(|p| p.ranking.clone())
        } else {
            self.preview
                .as_ref()
                .and_then(|p| p.ranking.as_ref())
                .filter(|rank| rank.awaiting_selection())
                .map(|rank| std::sync::Arc::new(rank.select(self.chosen.clone())))
        };
        let mut space = if checking || locate.is_some() {
            self.space.clone()
        } else if reviewed || request.options.ranking.is_some() {
            self.space.take()
        } else {
            None
        };
        let root = files.engine.cwd().to_owned();
        let check =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::StoryContext);
        let indexed =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::StoryContext);
        let finish =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::StoryContext);
        let chat = chat.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        self.notice.clear();
        // An optional check can fail or request an unusable passage.
        // Keep the original pinned preview available for a fresh, verified send.
        if !checking && !saving && !reopening && locate.is_none() {
            self.clear();
        }
        self.target = Some(target);
        files.engine.spawn(async move {
            let mut jump_guard = None;
            let result = async {
                let (shown, reply, request, root, marker, chat, model, space, runtime, guard, tokens) =
                    tokio::task::spawn_blocking(move || -> Result<_> {
                        let lease = check().map_err(anyhow::Error::msg)?;
                        check_context_grants(&lease, &request.options)?;

                        if let Some(local) = &local {
                            ensure!(runtime.story_model().as_ref() == Some(local), "Local embedding settings changed");
                            match &space {
                                Some(pinned) => pinned.verify(local, request.options.ranking.as_deref())?,
                                None => {
                                    ensure!(!reviewed && request.options.ranking.is_none(), "Review search sources again");
                                    space = Some(Box::new(StorySpace::capture(local)?));
                                }
                            }
                        }
                        if request.options.style {
                            lease.require(ActionKind::WriterStyle)?;
                        }
                        let mut shown = match (operation, expected) {
                            (Operation::Preview, _) => request.preview(&root)?,
                            (Operation::Reopen,_)=>request.reopen_preview(&root,&model.provider,&model.id)?,
                            (Operation::SavePreview,Some(previous))=>previous,
                            (Operation::Expand(link), Some(previous)) => request.expand(&root, &previous, &link)?,
                            (Operation::RemovePlanning(i), Some(previous)) => request.remove_planning_source(&root,&previous,i)?,
                            (Operation::Approve | Operation::CheckEvidence | Operation::Locate(..), Some(previous)) => {
                                request.verify(&root, &previous)?;
                                previous
                            }
                            _ => anyhow::bail!("Prepare a preview first."),
                        };
                        ensure!(
                            marker(&shown)
                                && chat.model().as_ref() == Some(&model)
                                && chat.context_window().map(|window| runtime.isolated_limits(&model, window as usize))
                                == Some((request.context_window, request.output_reserve)),
                            "Save or resolve changed evidence and verify the model before previewing again."
                        );
                        if saving {
                            request.save_preview(&root,&shown,&model.provider,&model.id)?;
                        }
                        if locate.is_some() {
                            let review = if let Some((manuscript, revision)) = curation {
                                let book = manuscript.context("Choose a saved manuscript scene.")?;
                                let scene = book.scenes.iter().find(|s| s.path() == request.path)
                                    .context("This passage is no longer in the manuscript.")?;
                                let review = qt_novel::story_ledger::open(&root, &book)?;
                                ensure!(digest(&scene.read(&root)?) == revision,
                                    "The saved scene changed. Reopen it before reviewing memory.");
                                Some(Arc::new(review))
                            } else {
                                None
                            };
                            return Ok((shown, None, request, root, marker, chat, model, space, runtime, Some((Arc::new(lease), review)), None));
                        }
                        let tokens = if !saving && !checking && shown.review.is_none()
                            && shown.ranking.as_ref().is_none_or(|r| !r.awaiting_selection()) {
                            runtime.loaded_input_tokens(&model, SYSTEM, &shown.prompt, request.output_reserve)
                        } else {
                            None
                        };
                        if approve {
                            ensure!(tokens.is_none_or(|n| n <= shown.input_limit),
                                "The local tokenizer reports too much context. Remove evidence and preview again.");
                        }
                        let reply = if checking {
                            let check = shown.evidence_check()?;
                            Some(chat.isolated_completion_for(Some(&model), EVIDENCE_SYSTEM, check.prompt)?)
                        } else if approve {
                            if let Some(corpus) = &shown.review {
                                let pinned = space.as_mut().context("Choose a local embedding model")?;
                                drop(lease);
                                let rank = runtime.rank_story_sources(pinned, corpus, || marker(&shown))?;
                                let lease = indexed().map_err(anyhow::Error::msg)?;
                                check_context_grants(&lease, &request.options)?;
                                if request.options.style {
                                    lease.require(ActionKind::WriterStyle)?;
                                }
                                request.verify(&root, &shown)?;
                                request.options.ranking = Some(std::sync::Arc::new(rank));
                                shown = request.preview(&root)?;
                                ensure!(marker(&shown), "Source changed during semantic search");
                                None
                            } else {
                                ensure!(shown.ranking.as_ref().is_none_or(|r| !r.awaiting_selection()), "Select search results and preview first.");
                                Some(chat.isolated_completion_for(
                                Some(&model),
                                SYSTEM,
                                shown.prompt.clone(),
                            )?) }
                        } else {
                            None
                        };
                        Ok((shown, reply, request, root, marker, chat, model, space, runtime, None, tokens))
                    })
                    .await??;
                let Some(reply) = reply else {
                    if let (Some((index, action)), Some((lease, review))) = (locate,guard) {
                        let weak = Arc::downgrade(&lease);
                        jump_guard = Some(lease);
                        return Ok(Response::Located(index, action, weak, review));
                    }
                    if saving {return Ok(Response::Saved);}
                    if reopening {return Ok(Response::Reopened(Box::new(shown), tokens));}
                    return Ok(Response::Prepared(Box::new(shown), space, expanding, tokens));
                };
                let answer = reply.await??;
                tokio::task::spawn_blocking(move || {
                    if let Some(space) = &space {
                        space.verify(&runtime.story_model().context("Local embedding model unavailable")?, request.options.ranking.as_deref())?;
                    }
                    let lease = finish().map_err(anyhow::Error::msg)?;
                        check_context_grants(&lease, &request.options)?;

                    if request.options.style {
                        lease.require(ActionKind::WriterStyle)?;
                    }
                    let (proposal,reply) = if checking {
                        let proposal = request.resolve_evidence(&root,&shown,&answer)?
                            .map(|(reason, expanded)| Proposal {
                                reason,
                                local_tokens: runtime.loaded_input_tokens(&model, SYSTEM, &expanded.prompt, request.output_reserve),
                                preview: Box::new(expanded),
                            });
                        ensure!(proposal.as_ref().is_none_or(|p|marker(&p.preview)), "Proposed evidence changed.");
                        (proposal,None)
                    } else {
                        (None,Some(request.accept_feedback(&root,&shown,&answer)?))
                    };
                    ensure!(
                        marker(&shown)
                            && chat.model().as_ref() == Some(&model)
                            && chat.context_window().map(|window| runtime.isolated_limits(&model, window as usize))
                                == Some((request.context_window, request.output_reserve)),
                        "Draft or model changed. Response discarded."
                    );
                    Ok(match reply {
                        Some((text,notes))=>Response::Reply(text,notes,Box::new(shown),space,tokens),
                        None=>Response::Checked(proposal),
                    })
                })
                .await?
            }
            .await;
            if tx.try_send(result).is_ok() && jump_guard.is_some() {
                // Like Outline, expire a grant if the tab stops polling.
                let _ = tokio::time::timeout(std::time::Duration::from_secs(1), tx.closed()).await;
            }
            drop(jump_guard);
        });
    }
    fn ui(&mut self, ui: &mut egui::Ui, files: &mut Files, chat: &Conversation, runtime: &Runtime) {
        // Cached layouts may outlive a CLI revoke. Check visibility changes
        // on a worker, independently of the live operation leases.
        let frame = ui.ctx().cumulative_frame_nr();
        if self
            .last_frame
            .replace(frame)
            .is_some_and(|last| frame.saturating_sub(last) > 1)
        {
            self.availability = Availability::Check;
        }
        if matches!(self.availability, Availability::Check) {
            let check = crate::manuscript::authorize(
                &files.engine,
                &files.binding,
                ActionKind::StoryContext,
            );
            let (tx, rx) = async_channel::bounded(1);
            self.availability = Availability::Checking(rx);
            files.engine.spawn(async move {
                let result = tokio::task::spawn_blocking(move || check().map(drop))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                let _ = tx.send(result).await;
            });
        }
        if let Availability::Checking(rx) = &self.availability {
            self.availability = match rx.try_recv() {
                Ok(Ok(())) => Availability::Ready,
                Ok(Err(reason)) => Availability::Unavailable(reason),
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(_) => Availability::Unavailable("Package check stopped.".into()),
            };
        }
        if let Availability::Unavailable(reason) = &self.availability {
            ui.heading("Story Memory unavailable");
            ui.label(reason);
            if ui.button("Workspace packages…").clicked() {
                files.manage_packages = true;
            }
            if ui.button("Check again").clicked() {
                self.notice.clear();
                self.availability = Availability::Check;
                ui.ctx().request_repaint();
            }
            return;
        }
        let mut open_memory = false;
        let mut reveal_added = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Ok(Ok(Response::Saved)) => {
                    self.impact = Default::default();
                    self.notice = "Preview saved locally. No prose or approval stored.".into();
                }
                Ok(Ok(Response::Reopened(shown, tokens))) => {
                    self.local_tokens = tokens;
                    self.reply.clear();
                    self.notes.clear();
                    self.located = None;
                    self.planning_index = 0;
                    self.preview = Some(*shown);
                    self.notice = "Saved preview verified. Review it before sending.".into();
                }
                Ok(Ok(Response::Checked(proposal))) => {
                    if proposal.is_none() {
                        self.notice = "The model requested no additional context.".into();
                    }
                    self.proposal = proposal;
                }
                Ok(Ok(Response::Prepared(shown, space, expanding, tokens))) => {
                    self.local_tokens = tokens;
                    reveal_added = expanding;
                    self.space = space;
                    self.preview = Some(*shown);
                }
                Ok(Ok(Response::Located(index, action, lease, review))) => {
                    if let Some(_grant) = lease.upgrade()
                        && let Some(target) = &self.target
                        && self
                            .current_target(files, chat, runtime)
                            .is_ok_and(|actual| target == &actual)
                        && let Some(span) = self.notes.get(index).and_then(|note| note.span)
                        && (action != NoteAction::Reveal
                            || files.reveal_open_range(&target.path, span))
                    {
                        ui.ctx().request_repaint();
                        if let Some(review) = review {
                            match self.ledger.curate(files, &self.notes[index], review) {
                                Ok(()) => {
                                    self.clear();
                                    self.options = Options::default();
                                    open_memory = true;
                                }
                                Err(error) => self.notice = error.to_string(),
                            }
                        } else if action == NoteAction::Reveal {
                            self.located = Some(span);
                        } else if let Some(decision) = self.decisions.get_mut(index) {
                            *decision = Some(action);
                        }
                    } else {
                        self.clear();
                        self.notice =
                            "The draft or access changed. Review the passage again.".into();
                    }
                }
                Ok(Ok(Response::Reply(answer, notes, shown, space, tokens))) => {
                    self.local_tokens = tokens;
                    self.decisions = vec![None; notes.len()];
                    self.notes = notes;
                    self.reply = answer;
                    self.preview = Some(*shown);
                    self.space = space;
                }
                Ok(Err(e)) => {
                    self.notice = format!("{e:#}");
                    self.availability = Availability::Check;
                    ui.ctx().request_repaint();
                }
                Err(_) => self.notice = "Context worker stopped.".into(),
            }
            self.pending = None;
        }
        let scene = files.selected_scene().is_some();
        let prior = (
            self.options.route.clone(),
            self.options.active.clone(),
            self.options.shared_with.clone(),
        );
        if scene
            && files.tool(ActionKind::Preview).is_some()
            && files.tool(ActionKind::Branches).is_some()
        {
            self.routes
                .ui(ui, files, self.arrival.as_ref(), &mut self.options);
        } else {
            self.options.route = None;
            self.options.active = None;
            self.options.shared_with = None;
            self.routes = routes::Picker::default();
        }
        if prior
            != (
                self.options.route.clone(),
                self.options.active.clone(),
                self.options.shared_with.clone(),
            )
        {
            self.planning_index = 0;
            self.options.facts = false;
            self.options.query.clear();
            self.options.excluded.clear();
        }
        let branch = self.options.has_route();
        let bible = files.tool(ActionKind::StoryBible).is_some();
        let can_plan = scene && (!branch || (bible && self.options.shared_with.is_none()));
        if branch {
            if !bible || !matches!(self.options.audience, Audience::Character(_)) {
                self.options.audience = Audience::Reader;
            }
            self.options.summaries = false;
            self.options.examples = false;
            self.options.style = false;
        }
        let prior_search = (self.options.task, self.options.query.clone());
        let was_planning = self.options.task == Task::Plan;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.options.task, Task::Continue, "Continue");
            ui.selectable_value(&mut self.options.task, Task::LineEdit, "Line edit");
            ui.selectable_value(&mut self.options.task, Task::Review, "Continuity");
            ui.selectable_value(&mut self.options.task, Task::Style, "Style");
            ui.selectable_value(&mut self.options.task, Task::Pacing, "Pacing");
            if !branch {
                ui.selectable_value(&mut self.options.task, Task::Extract, "Speakers & events");
            }
            if can_plan {
                ui.selectable_value(&mut self.options.task, Task::Plan, "Plan");
            }
        });
        if (!can_plan && self.options.task == Task::Plan)
            || (branch && self.options.task == Task::Extract)
        {
            self.options.task = Task::Continue;
        }
        let planning = self.options.task == Task::Plan;
        if was_planning != planning || !scene {
            self.options.audience = if planning {
                Audience::Author
            } else {
                Audience::Reader
            };
            self.options.facts = false;
        }
        if planning && branch {
            self.options.audience = Audience::Author;
            self.options.facts = false;
        }
        let task = self.options.task;
        let extracting = task == Task::Extract;
        if extracting {
            self.options = Options {
                task,
                ..Default::default()
            };
            ui.weak("Find possible speakers and events in this passage only. Review each suggestion before keeping it for this session.");
        } else if task.is_editorial() {
            self.options.audience = Audience::Reader;
            self.options.facts = false;
            self.options.summaries &= task != Task::Style;
            self.options.examples &= task != Task::Pacing;
            ui.weak("Cited feedback on this passage · reader scope only. No notebook facts or private state.");
        }
        if let Some(doc) = files.active() {
            ui.strong(format!(
                "{} · {}",
                doc.path().display(),
                if files.selected_excerpt().is_some() {
                    "selection"
                } else {
                    "whole draft"
                }
            ));
        }
        ui.horizontal_wrapped(|ui| {
            let named = matches!(
                self.options.audience,
                Audience::Character(_) | Audience::Narrator(_)
            );
            let allow_style = !branch && !named && task.allows_style() && files.has_writer_style();
            self.options.style &= allow_style;
            if allow_style {
                ui.checkbox(&mut self.options.style, "Writer Style");
            }
            if scene
                && !(branch && planning)
                && !task.is_editorial()
                && (bible
                    || (!branch
                        && matches!(
                            self.options.audience,
                            Audience::Author | Audience::World | Audience::Narrator(_)
                        )))
            {
                ui.checkbox(
                    &mut self.options.facts,
                    if planning {
                        "Include private state"
                    } else {
                        "Disclosed facts"
                    },
                );
            }
        });
        if scene && !extracting {
            let before = self.options.audience.clone();
            ui.horizontal_wrapped(|ui| {
                if planning && branch {
                    ui.strong("Private author plan");
                } else if planning {
                    ui.selectable_value(
                        &mut self.options.audience,
                        Audience::Author,
                        "Author plans",
                    );
                    ui.selectable_value(&mut self.options.audience, Audience::World, "World state");
                } else if !task.is_editorial() {
                    ui.selectable_value(&mut self.options.audience, Audience::Reader, "Reader");
                    if (!branch || bible)
                        && ui
                            .selectable_label(
                                matches!(self.options.audience, Audience::Character(_)),
                                "Character",
                            )
                            .clicked()
                    {
                        self.options.audience = Audience::Character(String::new());
                    }
                    if !branch
                        && ui
                            .selectable_label(
                                matches!(self.options.audience, Audience::Narrator(_)),
                                "Narrator",
                            )
                            .clicked()
                    {
                        self.options.audience = Audience::Narrator(String::new());
                    }
                }
            });
            if !branch && let Audience::Character(id) = &mut self.options.audience {
                self.ledger.character_picker(ui, id);
            }
            if let Audience::Character(id) | Audience::Narrator(id) = &mut self.options.audience {
                ui.add(
                    egui::TextEdit::singleline(id)
                        .hint_text("Viewpoint name or @ID")
                        .char_limit(129),
                );
            }
            if before != self.options.audience {
                self.options.excluded.clear();
                self.options.facts = false;
            }
            if matches!(
                self.options.audience,
                Audience::Character(_) | Audience::Narrator(_)
            ) {
                self.options.style = false;
            }
            if branch && self.options.audience == Audience::Reader {
                ui.weak(if self.options.shared_with.is_some() {
                    "Shared reader evidence only. Choice labels and path-specific facts stay out of the request."
                } else {
                    "Reader route · up to eight earlier passages. Search within the chosen path."
                });

                ui.add(
                    egui::TextEdit::singleline(&mut self.options.query)
                        .hint_text("Search earlier visits")
                        .char_limit(100),
                );
            } else if self.options.audience == Audience::Reader {
                ui.horizontal_wrapped(|ui| {
                    if task != Task::Style {
                        ui.checkbox(&mut self.options.summaries, "Summaries");
                    }
                    if task != Task::Pacing {
                        ui.checkbox(&mut self.options.examples, "Approved examples");
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.options.query)
                            .hint_text("Search earlier passages")
                            .char_limit(100),
                    );
                });
            } else {
                self.options.summaries = false;
                self.options.examples = false;
                self.options.query.clear();
                ui.weak(if branch && planning {
                    "Start with working prose. Choose individual threads and relationship changes in the preview."
                } else if branch && self.options.facts {
                    "Only working prose and this character’s earlier knowledge. Reader passages stay private."
                } else if branch {
                    "Working prose only. Turn on Disclosed facts to add what this character already knows."
                } else if !planning {
                    "Only working prose and optional disclosed facts. Author rules and Writer Style stay private."
                } else {
                    "Reader summaries, examples and search are excluded for this viewpoint."
                });
            }
        }
        if scene
            && self.options.audience == Audience::Reader
            && !self.options.query.trim().is_empty()
        {
            ui.checkbox(&mut self.options.semantic, "Semantic search")
                .on_hover_text("Review eligible earlier passages before embedding them with the configured local model.");
        } else {
            self.options.semantic = false;
        }
        if !self.options.semantic
            || branch
            || self.options.task != prior_search.0
            || self.options.query != prior_search.1
            || self.target.as_ref().is_some_and(|target| {
                files
                    .active()
                    .is_none_or(|doc| doc.session() != target.session)
            })
        {
            self.options.semantic_page = 0;
        }
        if files.novel.is_some() && !branch && !extracting {
            self.ledger.poll_jump(files);
            if self.ledger.poll() {
                self.library.refresh_decisions();
                self.clear();
            }
            egui::CollapsingHeader::new("State changes · author review")
                .open(open_memory.then_some(true))
                .show(ui, |ui| {
                    if open_memory {
                        ui.scroll_to_cursor(Some(egui::Align::Min));
                    }
                    if let Some(source) = self.ledger.ui(ui, files) {
                        files.open_source(source.path.clone());
                        self.source = Some(source);
                    }
                });
            if std::mem::take(&mut self.ledger.invalidated) {
                self.clear();
                self.notice.clear();
            }
            if self.library.poll() {
                self.clear();
            }
            ui.collapsing("Author library · summaries and examples", |ui| {
                let mut jump = None;
                self.library.ui(ui, files, &mut jump);
                if let Some(source) = jump {
                    files.open_source(source.path.clone());
                    self.source = Some(source);
                }
            });
        }
        ui.collapsing("Saved tasks · project", |ui| self.impact.ui(ui, files));
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        let target = self.current_target(files, chat, runtime);
        if self.target.is_some() && self.target.as_ref() != target.as_ref().ok() {
            self.clear();
            self.notice = "Input changed. Prepare a fresh preview.".into();
        }
        let target = match target {
            Ok(t) => t,
            Err(e) => {
                ui.label(e.to_string());
                return;
            }
        };
        ui.weak(format!(
            "{} · {} · isolated, no tools or history",
            target.model.provider, target.model.id
        ));
        if !self.notes.is_empty() {
            ui.separator();
            if extracting {
                ui.strong("Possible speakers and events");
                ui.weak(
                    "Kept only until you finish this review. No changes to prose or story facts.",
                );
            } else {
                ui.strong("Editorial suggestions");
                ui.weak("No changes applied");
            }
            for (index, note) in self.notes.iter().enumerate() {
                if let Some(kind) = note.kind {
                    use qt_novel::story_context::ProposalKind;
                    ui.strong(match kind {
                        ProposalKind::Speaker => "Possible speaker",
                        ProposalKind::Event => "Possible event",
                    });
                }
                ui.label(format!("“{}”", note.quote));
                ui.label(&note.advice);
                if let Some(support) = &note.support {
                    ui.weak(support);
                }
                if note.span.is_some() {
                    let mut action = None;
                    ui.push_id(index, |ui| {
                        if ui.button("Show in draft").clicked() {
                            action = Some(NoteAction::Reveal);
                        }
                        if note.kind.is_some() {
                            let decision = self.decisions[index];
                            if scene && decision != Some(NoteAction::Dismiss)
                                && ui.button("Review as memory").on_hover_text(
                                    "Finish this review and start a private draft. Nothing is saved until you stage it."
                                ).clicked() {
                                action = Some(NoteAction::Curate);
                            }
                            ui.horizontal_wrapped(|ui| {
                                for (value, label, selected) in [
                                    (NoteAction::Keep, "Keep", "Kept"),
                                    (NoteAction::Dismiss, "Dismiss", "Dismissed"),
                                ] {
                                    let active = decision == Some(value);
                                    if ui
                                        .selectable_label(
                                            active,
                                            if active { selected } else { label },
                                        )
                                        .clicked()
                                        && !active
                                    {
                                        action = Some(value);
                                    }
                                }
                            });
                        }
                    });
                    if let Some(action) = action {
                        self.start(
                            files,
                            chat,
                            target,
                            Operation::Locate(index, action),
                            runtime,
                        );
                        return;
                    }
                } else {
                    ui.weak("This phrase appears more than once in the passage.");
                }
                ui.separator();
            }
            if ui.button("Finish review").clicked() {
                self.clear();
            }
            return;
        }
        if self.options.semantic && !branch {
            let page = self.options.semantic_page;
            let next = self.preview.as_ref().is_some_and(|preview| {
                preview
                    .review
                    .as_ref()
                    .is_some_and(|corpus| corpus.has_next_page())
                    || preview
                        .ranking
                        .as_ref()
                        .is_some_and(|rank| rank.has_next_page())
            });
            if page > 0 || next {
                let mut requested = None;
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Source page {}", page + 1));
                    if page > 0 && ui.small_button("Previous page").clicked() {
                        requested = Some(page - 1);
                    }
                    if next && ui.small_button("Next page").clicked() {
                        requested = Some(page + 1);
                    }
                });
                if let Some(page) = requested {
                    // Approval, hits and selected passages belong to one reviewed
                    // source set. Browsing never starts embedding or a model call.
                    self.clear();
                    self.options.semantic_page = page;
                    let mut target = target;
                    target.options.semantic_page = page;
                    self.start(files, chat, target, Operation::Preview, runtime);
                    return;
                }
            }
        }
        if let Some(rank) = self
            .preview
            .as_ref()
            .and_then(|shown| shown.ranking.as_ref())
            .filter(|rank| rank.awaiting_selection())
        {
            ui.separator();
            ui.strong("Choose related passages");
            ui.weak("Only checked results will be added to the next preview. Exact matches are included separately.");
            if rank.candidates().next().is_none() {
                ui.weak("No additional matches.");
            }
            for hit in rank.candidates() {
                let key = hit.key();
                let mut checked = self.chosen.contains(&key);
                if ui.checkbox(&mut checked, hit.text.trim()).changed() {
                    if checked {
                        self.chosen.insert(key);
                    } else {
                        self.chosen.remove(&key);
                    }
                }
                if target.options.has_route() {
                    ui.weak(&hit.kind);
                }
                if let Some(source) = hit.sources.first() {
                    if ui.link(source.path.display().to_string()).clicked() {
                        files.open_source(source.path.clone());
                        self.source = Some(source.clone());
                    }
                } else {
                    ui.weak("Rendered variant");
                }
            }
            if ui.button("Preview selected passages").clicked() {
                self.start(files, chat, target, Operation::Preview, runtime);
            }
            return;
        }
        if ui
            .button(if self.options.semantic {
                "Review search sources"
            } else {
                "Preview story context"
            })
            .clicked()
        {
            self.start(files, chat, target, Operation::Preview, runtime);
            return;
        }
        if !self.options.semantic && self.options.active.is_none() && self.proposal.is_none() {
            let mut operation = None;
            ui.horizontal_wrapped(|ui|{
                if ui.small_button("Reopen saved preview").on_hover_text("Use the same file, selection, task, viewpoint, route, search and model. Checks saved sources again without sending.").clicked(){
                    operation=Some(Operation::Reopen);
                }
                if self.preview.is_some() && ui.small_button("Save preview").on_hover_text("Replace the local record for this file, selection, task, viewpoint and route. Only fingerprints and numbered source choices are saved.").clicked(){
                    operation=Some(Operation::SavePreview);
                }
            });
            if let Some(op) = operation {
                self.start(files, chat, target, op, runtime);
                return;
            }
        }
        if !self.reply.is_empty() {
            ui.separator();
            ui.strong("Suggestion · no changes applied");
            ui.label(&self.reply);
        }
        if !self.options.excluded.is_empty()
            && ui.small_button("Restore excluded sections").clicked()
        {
            self.options.excluded.clear();
            self.clear();
            return;
        }
        if let Some(shown) = &self.preview {
            ui.separator();
            ui.strong(&shown.scope);
            if let Some(name) = &self.options.shared_with
                && self.options.facts
            {
                ui.collapsing("Path differences · author only", |ui| {
                    ui.weak("These disclosures are excluded from the request.");
                    for (label, claims) in [
                        self.options.route.as_deref().unwrap_or("Current reader"),
                        name.as_str(),
                    ]
                    .into_iter()
                    .zip(&shown.divergent)
                    {
                        ui.strong(format!("{label} only · {}", claims.len()));
                        for claim in claims.iter().take(20) {
                            ui.label(&claim[..claim.floor_char_boundary(1024.min(claim.len()))]);
                        }
                        if claims.len() > 20 {
                            ui.weak("Showing the first 20 disclosures.");
                        }
                    }
                });
            }
            if let Some(local) = &target.local {
                ui.label(format!("Local embedding model · {}", local.id))
                    .on_hover_text(&local.path);
                if let Some(corpus) = &shown.review {
                    ui.label(format!("Query · {}{}", local.query_prefix, corpus.query()));
                    let count = corpus.passages().len();
                    let noun = if count == 1 { "passage" } else { "passages" };
                    ui.label(format!("{count} earlier {noun} · temporary local index"));
                    if branch && corpus.truncated {
                        ui.weak("Limited to 128 unique earlier lines of at most 1,024 bytes. Some lines were skipped.");
                    } else if !branch {
                        ui.weak("Only this page will be searched locally. Changing pages clears the results.");
                        if corpus.limit_reached() {
                            ui.weak("Search limit reached. Some earlier material could not be included.");
                        } else if corpus.truncated {
                            ui.weak("Up to 32 pages of 128 unique lines. Lines over 1,024 bytes are skipped.");
                        }
                    }
                    if ui.button("Approve local search").clicked() {
                        self.start(files, chat, target, Operation::Approve, runtime);
                        return;
                    }
                    for passage in corpus.passages() {
                        if target.options.has_route() {
                            ui.weak(&passage.kind);
                        }
                        if let Some(source) = passage.sources.first() {
                            if ui.link(source.path.display().to_string()).clicked() {
                                files.open_source(source.path.clone());
                                self.source = Some(source.clone());
                            }
                        } else {
                            ui.weak("Rendered variant");
                        }
                        ui.label(format!("{}{}", local.document_prefix, passage.text));
                    }
                    return;
                }
            }
            ui.label(format!(
                "Estimated {} / {} input tokens · {} reserved for output and reasoning",
                shown.estimated_input, shown.input_limit, target.output
            ));
            if let Some(tokens) = self.local_tokens {
                ui.label(format!(
                    "Local tokenizer · {tokens} input tokens including formatting"
                ));
            }
            ui.weak("Conservative estimate of one token per UTF-8 byte plus 512 for framing.");
            if let Some(version) = shown.library_revision {
                ui.weak(format!("Library revision {version}"));
            }
            if shown.omitted > 0 {
                ui.weak(format!(
                    "{} eligible items omitted for budget",
                    shown.omitted
                ));
            }
            if let Some(proposal) = &self.proposal {
                let expanded = &proposal.preview;
                ui.group(|ui| {
                    ui.strong("Requested by the model · local preview");
                    ui.label(&proposal.reason);
                    if let Some(tokens) = proposal.local_tokens {
                        ui.label(format!("Revised local count · {tokens} input tokens"));
                    }
                    if let Some(delta) = expanded.sections.last() {
                        ui.strong(&delta.kind);
                        ui.label(&delta.text);
                        for source in &delta.sources {
                            ui.weak(source.path.display().to_string());
                        }
                    }
                    ui.label(format!(
                        "+{} · {} / {} estimated input tokens",
                        expanded.estimated_input - shown.estimated_input,
                        expanded.estimated_input,
                        expanded.input_limit
                    ));
                    ui.collapsing("Exact revised request", |ui| {
                        ui.label(SYSTEM);
                        ui.label(&expanded.prompt);
                    });
                    ui.weak("Nothing further is sent until you review and send.");
                });
                if ui.button("Use expanded preview").clicked() {
                    self.local_tokens = proposal.local_tokens;
                    self.preview = self.proposal.take().map(|p| *p.preview);
                } else if ui.button("Keep original").clicked() {
                    self.proposal = None;
                }
                return;
            }
            let mut expand = None;
            if planning && branch {
                let choices = shown.planning_sources();
                if choices.is_empty() {
                    ui.weak("No current threads or relationship changes on this path.");
                } else {
                    ui.group(|ui| {
                        ui.strong("Private sources");
                        ui.weak(
                            "Local until added. Includes up to 128 recent relationship changes.",
                        );
                        self.planning_index = self.planning_index.min(choices.len() - 1);
                        let title = |s: &qt_novel::story_context::Section| {
                            format!("{} · {}", s.text.lines().next().unwrap_or_default(), s.kind)
                        };
                        egui::ComboBox::from_id_salt("private_route_source")
                            .width(ui.available_width())
                            .truncate()
                            .selected_text(title(&choices[self.planning_index]))
                            .show_ui(ui, |ui| {
                                for (index, item) in choices.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.planning_index,
                                        index,
                                        title(item),
                                    );
                                }
                            });
                        let selected = &choices[self.planning_index];
                        if let Some(link) = shown.planning_expansion(self.planning_index) {
                            ui.weak(&selected.kind);
                            ui.label(&selected.text);
                            if ui.small_button("Add to preview").clicked() {
                                expand = Some(link);
                            }
                        } else if self.options.excluded.contains(&selected.key()) {
                            ui.weak("Excluded from this preview.");
                        } else if let Some(i) = shown.sections.iter().position(|s| s == selected) {
                            ui.weak(format!("Included in section {}.", i + 1));
                        } else {
                            ui.weak("Section limit reached.");
                        }
                    });
                }
            }
            let mut remove = None;
            let mut exclude = None;
            for (i, section) in shown.sections.iter().enumerate() {
                ui.push_id(i, |ui| {
                    let title = format!("{} · {} · ~{}", i + 1, section.kind, section.estimate());
                    let body = |ui: &mut egui::Ui| {
                            if let Some(reason) = shown.selection_reason(i) {
                                ui.weak(reason);
                            }
                            ui.label(&section.text);
                            if planning && shown.is_expanded(i) {
                                if ui.small_button("Remove from preview").clicked(){remove=Some(i);}
                            } else if i >= shown.required
                                && ui.small_button("Exclude and revise preview").clicked()
                            {
                                exclude = Some(section.key());
                            }
                            if let Some(event) = shown.incoming_event(i)
                                && ui.small_button("Preview incoming choice").on_hover_text("Review the choice that led here and the end of the preceding visit. Nothing is sent.").clicked() {
                                expand = Some(event);
                            }
                            if i > 0 {
                                for (index, link) in section.sources.iter().enumerate() {
                                    if let Some(action) = shown.expansion(i, index) {
                                        let (label, hint) = if planning {
                                            ("Preview cited words", "Add only the approved quotation for local review. Nothing is sent.")
                                        } else {
                                            ("Preview source passage", "Add up to 700 characters from this earlier scene for review. Nothing is sent.")
                                        };
                                        if ui.small_button(label).on_hover_text(hint).clicked() {
                                            expand = Some(action);
                                        }
                                    }
                                    if ui.link(link.path.display().to_string()).clicked() {
                                        files.open_source(link.path.clone());
                                        self.source = Some(link.clone());
                                    }
                                }
                            }
                    };
                    if shown.is_expanded(i) {
                        let heading = ui.strong(title);
                        ui.indent("added passage", body);
                        if reveal_added && i + 1 == shown.sections.len() {
                            heading.scroll_to_me(Some(egui::Align::Min));
                        }
                    } else {
                        ui.collapsing(title, body);
                    }
                });
            }
            if let Some(link) = expand {
                self.start(files, chat, target, Operation::Expand(link), runtime);
                return;
            }
            if let Some(i) = remove {
                self.start(files, chat, target, Operation::RemovePlanning(i), runtime);
                return;
            }
            if let Some(id) = exclude {
                self.options.excluded.insert(id);
                self.clear();
                return;
            }
            ui.collapsing("Exact provider request", |ui| {
                ui.label(SYSTEM);
                ui.label(&shown.prompt);
            });
            if self.reply.is_empty()
                && !planning
                && !extracting
                && self.options.audience == Audience::Reader
            {
                let check=ui.collapsing("Ask about missing context", |ui| {
                    let check=match shown.evidence_check(){
                        Ok(check)=>check,
                        Err(err)=>{ui.weak(err.to_string());return false;}
                    };
                    ui.label(format!("Separate request · ~{} input tokens",check.estimated_input));
                    ui.weak("Sends this preview and numbered choices. Any new excerpt stays local for your review.");
                    ui.collapsing("Exact evidence request",|ui|{ui.label(EVIDENCE_SYSTEM);ui.label(&check.prompt);});
                    ui.button("Send evidence check").clicked()
                });
                if check.body_returned == Some(true) {
                    self.start(files, chat, target, Operation::CheckEvidence, runtime);
                    return;
                }
            }
            if self.local_tokens.is_some_and(|n| n > shown.input_limit) {
                ui.label("Too much context for this model. Remove evidence and preview again.");
            } else if self.reply.is_empty() && ui.button("Send reviewed context").clicked() {
                self.start(files, chat, target, Operation::Approve, runtime);
            }
        }
    }
}
