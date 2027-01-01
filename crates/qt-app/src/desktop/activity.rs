mod feed;
pub(super) mod navigator;
use super::*;
use qt_core::activity::LiveRun;
use qt_core::activity::{ActivityStore, RecoveredRun, RunOutcome};
use std::collections::{HashMap, HashSet};

type Target = (PathBuf, String);

/// A stable UI target for an activity. It deliberately does not imply that
/// the target's project is the currently visible project.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ActivityTarget {
    pub(super) project: PathBuf,
    pub(super) session: String,
}

impl ActivityTarget {
    fn from_key((project, session): &Target) -> Self {
        Self {
            project: project.clone(),
            session: session.clone(),
        }
    }

    fn key(&self) -> Target {
        (self.project.clone(), self.session.clone())
    }
}

/// The authoritative presentation state for an activity in this UI process.
/// Review request IDs remain attached to the status so every consumer can use
/// the same snapshot without re-querying the mutation queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ActivityStatus {
    Review { request: String, deferred: bool },
    Input,
    WorkerActive,
    Running,
    Failed,
    Interrupted,
    Cancelled,
    Done,
    Pinned,
    InterruptedReview,
    RemoteReview,
    RemoteRun,
    Recovered(RunOutcome),
}

impl ActivityStatus {
    pub(super) fn review_request(&self) -> Option<&str> {
        match self {
            Self::Review { request, .. } => Some(request),
            _ => None,
        }
    }

    pub(super) fn needs_attention(&self) -> bool {
        matches!(
            self,
            Self::Review {
                deferred: false,
                ..
            } | Self::Input
                | Self::Failed
                | Self::Interrupted
                | Self::RemoteReview
                | Self::InterruptedReview
                | Self::Recovered(RunOutcome::Failed | RunOutcome::Interrupted)
        )
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Review { deferred: true, .. } => "Deferred".to_owned(),
            Self::Review { .. } => "Review".to_owned(),
            Self::Input => "Input".to_owned(),
            Self::WorkerActive => "Worker active".to_owned(),
            Self::RemoteReview => "Review in another window".to_owned(),
            Self::RemoteRun => "Running in another window".to_owned(),
            Self::Running => "Running".to_owned(),
            Self::Failed => "Failed".to_owned(),
            Self::Interrupted => "Interrupted".to_owned(),
            Self::Cancelled => "Cancelled".to_owned(),
            Self::Done => "Done".to_owned(),
            Self::Pinned => "Pinned".to_owned(),
            Self::InterruptedReview => "Interrupted review".to_owned(),
            Self::Recovered(outcome) => format!("{outcome:?}"),
        }
    }

    fn priority(&self) -> u8 {
        match self {
            Self::Review {
                deferred: false, ..
            }
            | Self::RemoteReview
            | Self::Input => 0,
            Self::Failed | Self::Interrupted | Self::InterruptedReview => 1,
            Self::Review { deferred: true, .. } | Self::Done => 3,
            _ => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActivityItem {
    pub(super) target: ActivityTarget,
    pub(super) status: ActivityStatus,
    pub(super) project_name: String,
    pub(super) activity_name: String,
    pub(super) pinned: bool,
}

impl ActivityItem {
    pub(super) fn label(&self) -> String {
        match &self.status {
            ActivityStatus::InterruptedReview => {
                format!("Interrupted review  ·  {}", self.project_name)
            }
            ActivityStatus::Recovered(_) => format!(
                "{}  ·  {}  ·  Previous run",
                self.status.label(),
                self.project_name
            ),
            _ => format!(
                "{}  ·  {}  ·  {}",
                self.status.label(),
                self.project_name,
                self.activity_name
            ),
        }
    }
}

/// One shared read model for the dock, Portfolio, project summaries and the
/// attention inbox. Build this once per frame and pass it to each surface.
#[derive(Clone, Debug, Default)]
pub(super) struct ActivityProjection {
    items: Vec<ActivityItem>,
}

impl ActivityProjection {
    pub(super) fn portfolio(&self) -> impl Iterator<Item = &ActivityItem> {
        self.items.iter()
    }

    pub(super) fn for_project(
        &self,
        project: &std::path::Path,
    ) -> impl Iterator<Item = &ActivityItem> {
        self.items
            .iter()
            .filter(move |item| item.target.project.as_path() == project)
    }

    pub(super) fn attention(&self) -> impl Iterator<Item = &ActivityItem> {
        self.items
            .iter()
            .filter(|item| item.status.needs_attention())
    }

    fn get(&self, target: &Target) -> Option<&ActivityItem> {
        self.items.iter().find(|item| {
            item.target.project.as_path() == target.0.as_path() && item.target.session == target.1
        })
    }
}

struct Preview {
    target: Target,
    return_focus: Option<egui::Id>,
    focus_summary: bool,
    initial: bool,
    restore_focus: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum QueueFilter {
    #[default]
    All,
    Running,
    Attention,
}

impl QueueFilter {
    fn includes(self, status: &ActivityStatus) -> bool {
        match self {
            Self::All => true,
            Self::Running => matches!(
                status,
                ActivityStatus::Running | ActivityStatus::WorkerActive | ActivityStatus::RemoteRun
            ),
            Self::Attention => status.needs_attention(),
        }
    }
}

#[derive(Default)]
pub(super) struct Activity {
    pub(super) timeline: Vec<qt_core::activity::ActivitySpan>,
    feed: Option<feed::Feed>,
    error: Option<String>,
    live: Vec<LiveRun>,
    live_decisions: Vec<(String, LiveRun)>,
    recovered: Vec<RecoveredRun>,
    decisions: Vec<(String, RecoveredRun)>,
    pins: HashSet<Target>,
    deferred: HashSet<(Target, String)>,
    peek: Option<Preview>,
    preview_generation: u64,
    last_focus: Option<egui::Id>,
    expanded: bool,
    queue_filter: QueueFilter,
    uploads: Vec<String>,
    destination: Option<(ActivityTarget, Option<String>)>,
}
impl Activity {
    pub(super) fn new(runtime: &Runtime) -> Self {
        Self {
            feed: (!runtime.options().no_session).then(|| feed::Feed::start(runtime.agent_home())),
            ..Default::default()
        }
    }
    pub(super) fn removed_project(&mut self, root: &std::path::Path) {
        self.pins.retain(|(project, _)| project != root);
        self.deferred.retain(|((project, _), _)| project != root);
        if self
            .destination
            .as_ref()
            .is_some_and(|(target, _)| target.project == root)
        {
            self.destination = None;
        }
        // The next projection closes a missing peek and restores keyboard focus.
    }

    pub(super) fn moved_thread(
        &mut self,
        from: &std::path::Path,
        to: &std::path::Path,
        session: &str,
    ) {
        let old = (from.to_owned(), session.to_owned());
        if self.pins.remove(&old) {
            self.pins.insert((to.to_owned(), session.to_owned()));
        }
        // A pin follows the conversation. Decisions belong to the issuing project.
        self.deferred.retain(|(target, _)| target != &old);
        if self
            .destination
            .as_ref()
            .is_some_and(|(target, _)| target.project == from && target.session == session)
        {
            self.destination = None;
        }
    }

    fn reviews(&mut self, w: &Workspace) -> HashMap<String, String> {
        let q = w.runtime.engine().mutation_queue();
        let mut reviews = HashMap::<String, String>::new();
        let pending = q.review_items();
        self.deferred.retain(|((project, _), request)| {
            project != &w.root || pending.iter().any(|(id, _)| id == request)
        });
        for (request, _) in pending {
            let Some(session) = q.session(&request) else {
                continue;
            };
            let key = (w.root.clone(), session.clone());
            let deferred = self.deferred.contains(&(key, request.clone()));
            let replace = reviews.get(&session).is_some_and(|current| {
                self.deferred
                    .contains(&((w.root.clone(), session.clone()), current.clone()))
            });
            if !reviews.contains_key(&session) || (replace && !deferred) {
                reviews.insert(session, request);
            }
        }
        reviews
    }
    pub(super) fn projection(
        &mut self,
        work: &[Workspace],
        projects: &[Project],
    ) -> ActivityProjection {
        let mut items = vec![];
        for w in work {
            // Query the queue once: its entries are then associated with all
            // thread IDs without a repeated full scan per thread.
            let reviews = self.reviews(w);
            for t in &w.threads {
                let key = (w.root.clone(), t.id.clone());
                let pinned = self.pins.contains(&key);
                let status = if let Some(request) = reviews.get(&t.id) {
                    ActivityStatus::Review {
                        request: request.clone(),
                        deferred: self.deferred.contains(&(key.clone(), request.clone())),
                    }
                } else if w.services.needs_input_for(&t.id) {
                    ActivityStatus::Input
                } else if w.runtime.subagents().session_has_active_workers(&t.id) {
                    ActivityStatus::WorkerActive
                } else if t.chat.busy() {
                    ActivityStatus::Running
                } else if !t.dismissed && t.chat.outcome().is_some() {
                    match t.chat.outcome() {
                        Some(RunOutcome::Failed) => ActivityStatus::Failed,
                        Some(RunOutcome::Interrupted) => ActivityStatus::Interrupted,
                        Some(RunOutcome::Cancelled) => ActivityStatus::Cancelled,
                        _ => ActivityStatus::Done,
                    }
                } else if pinned {
                    ActivityStatus::Pinned
                } else {
                    continue;
                };
                items.push(ActivityItem {
                    target: ActivityTarget::from_key(&key),
                    status,
                    project_name: w.name.clone(),
                    activity_name: t.name.clone(),
                    pinned,
                });
            }
        }
        // Recovered work exists before its project has been loaded into the
        // window. Do not activate a runtime or a plugin merely to show a peek.
        let previous = self
            .live_decisions
            .iter()
            .map(|(id, r)| (id, &r.project, ActivityStatus::RemoteReview))
            .chain(
                self.live
                    .iter()
                    .filter(|r| {
                        !work.iter().any(|w| {
                            w.root == r.project
                                && w.threads.iter().any(|t| t.chat.run_id() == Some(&r.id))
                        })
                    })
                    .map(|r| (&r.session, &r.project, ActivityStatus::RemoteRun)),
            )
            .chain(
                self.decisions
                    .iter()
                    .map(|(id, r)| (id, &r.project, ActivityStatus::InterruptedReview)),
            )
            .chain(
                self.recovered
                    .iter()
                    .map(|r| (&r.session, &r.project, ActivityStatus::Recovered(r.outcome))),
            );
        for (session, project, status) in previous {
            let Some(name) = work
                .iter()
                .find(|w| w.root == *project)
                .map(|w| &w.name)
                .or_else(|| {
                    projects
                        .iter()
                        .find(|p| p.path == *project && p.ssh.is_none())
                        .map(|p| &p.name)
                })
            else {
                continue;
            };
            let key = (project.clone(), session.clone());
            if let Some(item) = items
                .iter_mut()
                .find(|item| item.target.project == key.0 && item.target.session == key.1)
            {
                if matches!(
                    item.status,
                    ActivityStatus::Pinned
                        | ActivityStatus::Done
                        | ActivityStatus::Cancelled
                        | ActivityStatus::Failed
                        | ActivityStatus::Interrupted
                ) {
                    item.status = status;
                }
                continue;
            }
            items.push(ActivityItem {
                target: ActivityTarget::from_key(&key),
                status: status.clone(),
                project_name: name.clone(),
                activity_name: if matches!(
                    status,
                    ActivityStatus::RemoteReview | ActivityStatus::RemoteRun
                ) {
                    "Live thread"
                } else {
                    "Previous run"
                }
                .into(),
                pinned: self.pins.contains(&key),
            });
        }
        items.sort_by_key(|item| item.status.priority());
        ActivityProjection { items }
    }
    pub(super) fn peek_item(&mut self, item: &ActivityItem, return_focus: Option<egui::Id>) {
        // AT-SPI clients mark removed widgets defunct. Give recreated controls
        // fresh identities, even when reopening the same project and thread.
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.peek = Some(Preview {
            target: item.target.key(),
            return_focus,
            focus_summary: false,
            initial: true,
            restore_focus: false,
        });
    }

    fn close_preview(&mut self, ctx: &egui::Context) {
        if let Some(preview) = self.peek.take()
            && preview.restore_focus
            && let Some(id) = preview.return_focus
        {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    // A jump can load a saved conversation or an entire project. Never
    // transfer focus to the old workspace while that request is pending.
    pub(super) fn review(&mut self, root: &std::path::Path, session: &str, request: String) {
        self.destination = Some((
            ActivityTarget {
                project: root.to_owned(),
                session: session.into(),
            },
            Some(request),
        ));
    }

    pub(super) fn focus_destination(&mut self, workspace: &mut Workspace, page: &Page) {
        let Some((target, review)) = self.destination.take() else {
            return;
        };
        let thread = &mut workspace.threads[workspace.selected];
        if matches!(page, Page::Thread(..))
            && workspace.root == target.project
            && thread.id == target.session
        {
            workspace.layouts.show(Pane::Assistant);
            workspace.activities.companion = if review.is_some() && !workspace.activities.is_robot()
            {
                2
            } else {
                1
            };
            thread.chat.focus_activity(review);
        }
    }

    pub(super) fn shortcuts(
        &mut self,
        ctx: &egui::Context,
        projection: &ActivityProjection,
        shortcut: Option<Key>,
    ) {
        if egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let items = &projection.items;
        // A delayed frame can contain several complete presses. Resolve them
        // in order and present only the final target, keeping the invoker.
        let mut open = self.peek.is_some();
        let mut changed = false;
        let mut next = None;
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                else {
                    return true;
                };
                if *key == Key::Escape && open && !modifiers.any() {
                    open = false;
                    changed = true;
                    next = None;
                    return false;
                }
                if Some(*key) != shortcut || (modifiers.any() && !modifiers.shift_only()) {
                    return true;
                }
                if *repeat {
                    return false;
                }
                if !changed && let Some(preview) = &self.peek {
                    next = items.iter().position(|item| {
                        item.target.project == preview.target.0
                            && item.target.session == preview.target.1
                    });
                }
                changed = true;
                open = !items.is_empty();
                if open {
                    next = Some(match (next, modifiers.shift) {
                        (None, false) => 0,
                        (None | Some(0), true) => items.len() - 1,
                        (Some(i), true) => i - 1,
                        (Some(i), false) => (i + 1) % items.len(),
                    });
                }
                false
            });
        });
        if !changed {
            return;
        }
        let Some(next) = next else {
            self.close_preview(ctx);
            return;
        };
        let origin = self
            .peek
            .as_ref()
            .map_or_else(|| ctx.memory(|m| m.focused()), |p| p.return_focus);
        self.peek_item(&items[next], origin);
        if let Some(preview) = &mut self.peek {
            preview.initial = false;
            preview.focus_summary = true;
            preview.restore_focus = true;
        }
    }

    pub(super) fn bar_projection(
        &mut self,
        ui: &mut egui::Ui,
        projection: &ActivityProjection,
        shortcut: Option<Key>,
        uploads: &[String],
    ) {
        if self.uploads != uploads {
            self.uploads = uploads.to_vec();
        }
        let running = projection
            .portfolio()
            .filter(|item| QueueFilter::Running.includes(&item.status))
            .count();
        let attention = projection.attention().count();
        // Leave room for the shell's Inspector and status controls.
        let width = ui.available_width();
        let compact = width < 1390.;
        let narrow = width < 760.;
        if ui
            .add(egui::Button::new(RichText::new("Activity").strong()).frame(false))
            .clicked()
        {
            self.queue_filter = QueueFilter::All;
            self.expanded = true;
        }
        let running_label = if narrow {
            format!("{running} run")
        } else {
            format!("● {running} running")
        };
        if ui
            .small_button(running_label)
            .on_hover_text("Running work across all projects")
            .clicked()
        {
            self.queue_filter = QueueFilter::Running;
            self.expanded = true;
        }
        let attention_label = if narrow {
            format!("{attention} alerts")
        } else if compact {
            format!("● {attention} attention")
        } else {
            format!("● {attention} needs attention")
        };
        let attention_text = RichText::new(attention_label).color(if attention > 0 {
            ui.visuals().warn_fg_color
        } else {
            ui.visuals().weak_text_color()
        });
        if ui
            .small_button(attention_text)
            .on_hover_text("Reviews, input and failures across all projects")
            .clicked()
        {
            self.queue_filter = QueueFilter::Attention;
            self.expanded = true;
        }
        let hint = shortcut.map_or_else(
            || "Preview activity".to_owned(),
            |key| {
                format!(
                    "Next activity  {}\nPrevious activity  Shift+{}",
                    key.name(),
                    key.name()
                )
            },
        );
        if !narrow && let Some(item) = projection.portfolio().next() {
            let peek = ui.small_button("Peek").on_hover_text(hint);
            if peek.clicked() {
                self.peek_item(item, Some(peek.id));
            }
        }
        if ui
            .small_button(if compact {
                "Expand"
            } else {
                "All projects / Expand"
            })
            .on_hover_text("Open the activity queue for all projects")
            .clicked()
        {
            self.queue_filter = QueueFilter::All;
            self.expanded = true;
        }
    }

    fn queue(&mut self, ctx: &egui::Context, projection: &ActivityProjection) {
        if !self.expanded {
            return;
        }
        let mut open = true;
        let mut selected = None;
        egui::Window::new("Activity queue")
            .id(egui::Id::new("global-activity-queue"))
            .open(&mut open)
            .default_width(440.)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.queue_filter, QueueFilter::All, "All projects");
                    ui.selectable_value(&mut self.queue_filter, QueueFilter::Running, "Running");
                    ui.selectable_value(
                        &mut self.queue_filter,
                        QueueFilter::Attention,
                        "Needs attention",
                    );
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(420.)
                    .show(ui, |ui| {
                        let mut any = false;
                        for item in projection
                            .portfolio()
                            .filter(|item| self.queue_filter.includes(&item.status))
                        {
                            any = true;
                            ui.push_id((&item.target.project, &item.target.session), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(&item.project_name);
                                    ui.label(&item.activity_name);
                                    if item.status.needs_attention() {
                                        ui.colored_label(
                                            ui.visuals().warn_fg_color,
                                            item.status.label(),
                                        );
                                    } else {
                                        ui.weak(item.status.label());
                                    }
                                    let peek = ui.button("Inspect");
                                    if peek.clicked() {
                                        selected = Some((item, peek.id));
                                    }
                                });
                            });
                        }
                        if self.queue_filter == QueueFilter::All {
                            for status in &self.uploads {
                                any = true;
                                ui.label(status);
                            }
                        }
                        if !any {
                            ui.weak("No matching activity.");
                        }
                    });
            });
        self.expanded = open;
        if let Some((item, focus)) = selected {
            self.peek_item(item, Some(focus));
        }
    }
    pub(super) fn overlays(
        &mut self,
        ctx: &egui::Context,
        work: &mut [Workspace],
        action: &mut Option<Action>,
        projection: &ActivityProjection,
        shortcut: Option<Key>,
    ) {
        // A pointer click may already have surrendered the editor's focus
        // during the press frame. Retain the previous idle focus for peeks.
        let pointer = ctx
            .input(|i| i.pointer.any_pressed() || i.pointer.any_released() || i.pointer.any_down());
        if !pointer {
            self.last_focus = ctx.memory(|m| m.focused());
        }
        self.queue(ctx, projection);
        let Some(preview) = &mut self.peek else {
            return;
        };
        if std::mem::take(&mut preview.initial) {
            if pointer {
                // Pointer peeks leave the editor ready for continued typing.
                preview.return_focus = self.last_focus;
                if let Some(id) = self.last_focus {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            } else {
                // Keyboard and accessibility activation explicitly enter the
                // peek controls, with Escape returning to the invoker.
                preview.focus_summary = true;
                preview.restore_focus = true;
            }
        }
        let key = preview.target.clone();
        let focus_summary = std::mem::take(&mut preview.focus_summary);
        let Some(item) = projection.get(&key).cloned() else {
            self.close_preview(ctx);
            return;
        };

        let w = work.iter_mut().find(|w| w.root == key.0);
        let review = item.status.review_request().map(ToOwned::to_owned);
        let mut open = true;
        egui::Window::new("Activity")
            .fade_in(false)
            .fade_out(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.push_id(self.preview_generation, |ui| {
                    // Label paints its focus underline during add. Assign focus
                    // before that paint, within this preview's fresh ID scope.
                    if focus_summary {
                        let id = ui.next_auto_id();
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    let summary = ui.add(
                        egui::Label::new(RichText::new(item.label()).strong())
                            .wrap()
                            .selectable(false)
                            .sense(egui::Sense::focusable_noninteractive()),
                    );
                    // An initial, invisible sizing pass disables interaction
                    // and can surrender focus during widget registration.
                    if focus_summary && !summary.has_focus() {
                        summary.request_focus();
                    }
                    if let Some(key) = shortcut {
                        let name = key.name();
                        ui.weak(format!(
                            "{name} next  ·  Shift+{name} previous  ·  Esc close"
                        ));
                    } else {
                        ui.weak("Esc close");
                    }
                    match item.status {
                        ActivityStatus::RemoteReview => {
                            ui.label(
                                "A proposed change is waiting for review in the other window.",
                            );
                            return;
                        }
                        ActivityStatus::RemoteRun => {
                            ui.label("This thread is running in another window.");
                            return;
                        }
                        _ => {}
                    }
                    let mut thread = w.and_then(|w| w.threads.iter_mut().find(|t| t.id == key.1));
                    if self
                        .decisions
                        .iter()
                        .any(|(session, r)| r.project == key.0 && *session == key.1)
                    {
                        ui.label(
                            "Review interrupted. Ask for a fresh proposal in the original thread.",
                        );
                    }
                    if review.is_some() {
                        ui.strong("A proposed change needs review.");
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .button(if self.pins.contains(&key) {
                                "Unpin"
                            } else {
                                "Pin"
                            })
                            .clicked()
                            && !self.pins.remove(&key)
                        {
                            self.pins.insert(key.clone());
                        }
                        if let Some(request) = &review {
                            let defer = (key.clone(), request.clone());
                            if ui
                                .button(if self.deferred.contains(&defer) {
                                    "Restore"
                                } else {
                                    "Defer"
                                })
                                .clicked()
                            {
                                if !self.deferred.remove(&defer) {
                                    self.deferred.insert(defer);
                                }
                                self.close_preview(ctx);
                            }
                        }
                        if ui
                            .button(if review.is_some() { "Review" } else { "Jump" })
                            .clicked()
                        {
                            self.destination = Some((item.target.clone(), review));
                            self.expanded = false;
                            *action =
                                Some(Action::Visit(Page::Thread(key.0.clone(), key.1.clone())));
                            self.close_preview(ctx);
                        } else if review.is_none()
                            && !thread.as_ref().is_some_and(|t| t.chat.busy())
                            && ui.button("Dismiss").clicked()
                        {
                            if let Some(t) = thread.as_deref_mut() {
                                t.dismissed = true;
                            }
                            self.dismiss(
                                &key,
                                thread
                                    .as_ref()
                                    .and_then(|t| t.chat.run_id().zip(t.chat.outcome())),
                            );
                            self.close_preview(ctx);
                        }
                    });
                });
            });
        if !open {
            self.close_preview(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_projects() -> ActivityProjection {
        ActivityProjection {
            items: ["north", "south"]
                .map(|project| ActivityItem {
                    target: ActivityTarget {
                        project: project.into(),
                        session: "shared".into(),
                    },
                    status: ActivityStatus::InterruptedReview,
                    project_name: project.into(),
                    activity_name: "Draft".into(),
                    pinned: false,
                })
                .into(),
        }
    }

    #[test]
    fn pins_follow_moves_but_decisions_stay_with_their_owner() {
        let mut activity = Activity::default();
        let north: Target = ("north".into(), "shared".into());
        let south: Target = ("south".into(), "shared".into());
        let east: Target = ("east".into(), "shared".into());
        for key in [&north, &south] {
            activity.pins.insert(key.clone());
            activity.deferred.insert((key.clone(), "1".into()));
        }
        activity.review(&north.0, &north.1, "1".into());
        activity.moved_thread(&north.0, &east.0, &north.1);
        assert!(activity.destination.is_none());
        assert_eq!(activity.pins, HashSet::from([east.clone(), south.clone()]));
        assert_eq!(
            activity.deferred,
            HashSet::from([(south.clone(), "1".into())])
        );
        activity.review(&south.0, &south.1, "1".into());
        activity.removed_project(&south.0);
        assert_eq!(activity.pins, HashSet::from([east]));
        assert!(activity.deferred.is_empty());
        assert!(activity.destination.is_none());
    }

    #[test]
    fn burst_preserves_steps_dismissals_and_unrelated_chords() {
        let ctx = egui::Context::default();
        let projection = two_projects();
        let mut activity = Activity::default();
        let press = |key, modifiers, repeat| egui::Event::Key {
            key,
            modifiers,
            repeat,
            pressed: true,
            physical_key: None,
        };
        let step = press(Key::F4, Modifiers::NONE, false);
        let escape = press(Key::Escape, Modifiers::NONE, false);
        let alt = press(Key::F4, Modifiers::ALT, false);
        let mut burst = |events: Vec<egui::Event>| {
            ctx.input_mut(|i| i.events = events);
            activity.shortcuts(&ctx, &projection, Some(Key::F4));
            activity.peek.as_ref().map(|p| p.target.0.clone())
        };
        assert_eq!(
            burst(vec![
                step.clone(),
                step.clone(),
                press(Key::F4, Modifiers::NONE, true),
                alt.clone()
            ]),
            Some("south".into())
        );
        assert_eq!(ctx.input(|i| i.events.clone()), vec![alt]);
        assert_eq!(
            burst(vec![escape.clone(), step.clone()]),
            Some("north".into())
        );
        assert_eq!(burst(vec![step, escape]), None);
    }

    #[test]
    fn keyboard_preview_follows_project_identity_and_restores_the_invoker() {
        let ctx = egui::Context::default();
        let projection = two_projects();
        let mut activity = Activity::default();
        let mut origin = None;
        let mut frame = |key, modifiers, shortcut| {
            let mut action = None;
            let events = [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect();
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let launcher = ui.button("Launcher");
                    if origin.is_none() {
                        origin = Some(launcher.id);
                        launcher.request_focus();
                    }
                    activity.shortcuts(&ctx, &projection, shortcut);
                    activity.overlays(&ctx, &mut [], &mut action, &projection, shortcut);
                },
            );
            // The initial window may have an invisible sizing pass. A cached
            // preview must show focus on the very first painted frame.
            if key == Key::F3 && activity.preview_generation > 1 {
                let name = activity
                    .peek
                    .as_ref()
                    .unwrap()
                    .target
                    .0
                    .display()
                    .to_string();
                assert!(
                    output.shapes.iter().any(|clipped| {
                        matches!(&clipped.shape, egui::Shape::Text(text)
                        if text.galley.text().ends_with(&name) && text.underline.width > 0.)
                    }),
                    "missing first-frame focus indicator for {name}"
                );
            }
            output.drop_without_applying_deltas();
            assert!(action.is_none());
            let id = ctx.memory(|m| m.focused()).unwrap_or_else(|| {
                panic!(
                    "keyboard focus after {key:?} generation {}",
                    activity.preview_generation
                )
            });
            (activity.peek.as_ref().map(|p| p.target.0.clone()), id)
        };
        let shortcut = Some(Key::F3);
        let (none, launcher) = frame(Key::F3, Modifiers::ALT, shortcut);
        assert!(none.is_none());
        assert_eq!(frame(Key::F3, Modifiers::NONE, None), (None, launcher));
        let (north, summary) = frame(Key::F3, Modifiers::NONE, shortcut);
        assert_eq!(north, Some("north".into()));
        let (_, pin) = frame(Key::Tab, Modifiers::NONE, shortcut);
        assert_ne!(pin, summary);
        let (south, other) = frame(Key::F3, Modifiers::NONE, shortcut);
        assert_eq!(south, Some("south".into()));
        assert_ne!(other, pin);
        assert_eq!(frame(Key::F3, Modifiers::SHIFT, shortcut).0, north);
        assert_eq!(frame(Key::Escape, Modifiers::NONE, None), (None, launcher));
        let (again, reopened) = frame(Key::F3, Modifiers::NONE, shortcut);
        assert_eq!(again, north);
        assert_ne!(summary, reopened, "removed AT-SPI nodes must not be reused");
    }
}
