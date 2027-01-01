//! Author-only plans stay out of reader and model evidence.
use super::*;
use qt_novel::story_ledger::DecisionRef;
use qt_novel::{ThreadAction, ThreadBoard, ThreadPlan, ThreadState};

#[derive(Default)]
pub(super) struct Panel {
    board: Option<Arc<ThreadBoard>>,
    draft: Option<Draft>,
    selected: usize,
}

enum Draft {
    New(ThreadPlan),
    Relink(u64, Option<DecisionRef>),
    Beat(u64, ThreadState, String),
}

impl Panel {
    pub(super) fn includes_decisions(&self) -> bool {
        self.board.as_ref().is_some_and(|b| b.includes_decisions())
    }
    pub(super) fn editing(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn show(&mut self, board: Arc<ThreadBoard>) {
        if matches!(self.draft, Some(Draft::New(_))) {
            self.selected = board.threads.len().saturating_sub(1);
        }
        self.selected = self.selected.min(board.threads.len().saturating_sub(1));
        self.board = Some(board);
        self.draft = None;
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, j: &Journey, notice: &str) -> Option<Request> {
        let mut action = None;
        ui.collapsing("Story threads · author", |ui| {
            self.contents(ui, j, notice, &mut action);
        });
        action
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        j: &Journey,
        notice: &str,
        action: &mut Option<Request>,
    ) {
        ui.weak(format!(
            "Private plans through visit {} · {}",
            j.route.len_steps() + 1,
            j.route.current()
        ));
        if !notice.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, notice);
        }
        if self.draft.is_none()
            && ui
                .button(if self.board.is_none() {
                    "Inspect threads"
                } else {
                    "Reload threads"
                })
                .clicked()
        {
            *action = Some(Request::Threads(j.reader.clone(), j.route.clone(), None));
        }
        let Some(board) = self.board.as_ref() else {
            return;
        };
        if !board.legacy.is_empty() {
            ui.collapsing("Notebook · by scene", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("notebook_threads")
                    .max_height(150.)
                    .show(ui, |ui| {
                        for text in &board.legacy {
                            ui.label(text);
                        }
                    });
            });
        }
        if self.draft.is_none() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("New thread").clicked() {
                    self.draft = Some(Draft::New(ThreadPlan::default()));
                }
                if board.incoming.is_some() && ui.small_button("Track this choice").clicked() {
                    self.draft = Some(Draft::New(ThreadPlan {
                        consequences: Some(Default::default()),
                        ..Default::default()
                    }));
                }
            });
            if self.draft.is_some() {
                ui.ctx().request_repaint();
                return;
            }
            let pending = board.unresolved_payoffs();
            if pending > 0 {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "Ending · {pending} unresolved choice payoff{}",
                        if pending == 1 { "" } else { "s" }
                    ),
                );
            }
            if board.threads.is_empty() {
                ui.weak("No private threads on this path.");
                return;
            }
            let open = board
                .threads
                .iter()
                .filter(|t| !t.stale && t.state == ThreadState::Open)
                .count();
            let stale = board.threads.iter().filter(|t| t.stale).count();
            ui.label(format!(
                "{open} open · {stale} stale · {} total",
                board.threads.len()
            ));
            if board.threads.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.selected > 0, egui::Button::new("Previous"))
                        .clicked()
                    {
                        self.selected -= 1;
                    }
                    ui.label(format!("{} / {}", self.selected + 1, board.threads.len()));
                    if ui
                        .add_enabled(
                            self.selected + 1 < board.threads.len(),
                            egui::Button::new("Next"),
                        )
                        .clicked()
                    {
                        self.selected += 1;
                    }
                });
            }
        }
        if !matches!(self.draft, Some(Draft::New(_)))
            && let Some(t) = board.threads.get(self.selected)
        {
            ui.strong(&t.plan.title);
            if t.stale {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Review needed · historical only",
                );
            } else {
                ui.label(format!("{:?} · last seen at visit {}", t.state, t.last));
            }
            if let (Some(choice), Some(c)) = (&t.incoming, &t.plan.consequences) {
                show_choice(ui, choice);
                for (key, value) in [
                    ("Immediate", &c.immediate),
                    ("Delayed", &c.delayed),
                    ("Emotional", &c.emotional),
                    ("Thematic", &c.thematic),
                ] {
                    if !value.trim().is_empty() {
                        ui.label(format!("{key} · {value}"));
                    }
                }
            }
            for (key, value) in [
                ("Audience", &t.plan.audience),
                ("Payoff", &t.plan.payoff),
                ("Depends on", &t.plan.dependencies),
            ] {
                if !value.trim().is_empty() {
                    ui.label(format!("{key} · {value}"));
                }
            }
            egui::ScrollArea::vertical()
                .id_salt(("thread_history", t.id))
                .max_height(154.)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &t.history {
                        ui.weak(line);
                    }
                });
            if let Some(r) = &t.plan.decision
                && let Some((_, label)) = board.decisions.iter().find(|(key, _)| key == r)
            {
                ui.label(format!("Reader decision {label}"));
            }
            if board.includes_decisions() && !t.prior_decisions.is_empty() {
                ui.collapsing("Decision history", |ui| {
                    for prior in &t.prior_decisions {
                        revision(ui, "Previous", prior);
                    }
                    if let Some(current) = &t.plan.decision {
                        revision(ui, "Current", current);
                    }
                });
            }
            if t.invalid_decision {
                if !board.includes_decisions() {
                    ui.weak("Reload with Story Context enabled to review this decision.");
                } else if t.opened != j.route.len_steps() + 1 {
                    ui.weak(format!(
                        "Return to setup at visit {} to review the decision.",
                        t.opened
                    ));
                } else if let Some(old) = &t.plan.decision {
                    revision(ui, "Changed decision", old);
                    if board.decisions.is_empty() {
                        ui.weak("Approve a Reader decision in Story Memory, then reload threads.");
                    } else if self.draft.is_none() && ui.button("Review replacement").clicked() {
                        self.draft = Some(Draft::Relink(t.id, None));
                    }
                }
            } else if let Some(visit) = t.stale_since {
                if visit == j.route.len_steps() + 1 {
                    ui.weak("Review the prose and beats at this visit before confirming.");
                    if ui.button("Confirm passage and beats").clicked() {
                        *action = Some(Request::Threads(
                            j.reader.clone(),
                            j.route.clone(),
                            Some((board.clone(), ThreadAction::Confirm { id: t.id })),
                        ));
                    }
                } else {
                    ui.weak(format!(
                        "Return to visit {visit} to review the changed source."
                    ));
                }
            }
            if !t.stale && self.draft.is_none() && ui.button("Record a beat").clicked() {
                self.draft = Some(Draft::Beat(t.id, t.state, String::new()));
            }
        }
        let Some(draft) = &mut self.draft else { return };
        let save = match draft {
            Draft::New(plan) => {
                let mut ready = true;
                if let (Some(choice), Some(c)) = (&board.incoming, &mut plan.consequences) {
                    show_choice(ui, choice);
                    ui.weak("Add a consequence and a planned payoff. Excluded from reader and model previews.");
                    field(ui, &mut c.immediate, "Immediate consequence");
                    field(ui, &mut c.delayed, "Delayed consequence");
                    field(ui, &mut c.emotional, "Emotional consequence");
                    field(ui, &mut c.thematic, "Thematic consequence");
                    ready = c.has_notes();
                }
                field(ui, &mut plan.title, "Promise or question");
                field(ui, &mut plan.audience, "Intended audience");
                field(ui, &mut plan.payoff, "Planned payoff");
                field(ui, &mut plan.dependencies, "Depends on");
                if !board.decisions.is_empty() {
                    decision_picker(ui, board, &mut plan.decision);
                }
                ui.add_enabled(
                    ready
                        && !plan.title.trim().is_empty()
                        && (plan.consequences.is_none() || !plan.payoff.trim().is_empty()),
                    egui::Button::new(if plan.consequences.is_some() {
                        "Save choice plan"
                    } else {
                        "Open thread"
                    }),
                )
                .clicked()
                .then(|| ThreadAction::Open(plan.clone()))
            }
            Draft::Relink(id, selected) => {
                ui.weak("Choose a Reader decision for this setup. Prior links and beats stay in history. Review prior beats and changed prose at their visits.");
                decision_picker(ui, board, selected);
                selected.as_ref().and_then(|decision| {
                    let (_, label) = board.decisions.iter().find(|(key, _)| key == decision)?;
                    ui.label(label);
                    revision(ui, "Replacement", decision);
                    ui.button("Confirm new link")
                        .clicked()
                        .then(|| ThreadAction::Relink {
                            id: *id,
                            decision: decision.clone(),
                        })
                })
            }
            Draft::Beat(id, state, note) => {
                ui.horizontal_wrapped(|ui| {
                    for option in [
                        ThreadState::Open,
                        ThreadState::Dormant,
                        ThreadState::Resolved,
                    ] {
                        ui.selectable_value(state, option, format!("{option:?}"));
                    }
                });
                field(ui, note, "What changed on this visit?");
                ui.add_enabled(!note.trim().is_empty(), egui::Button::new("Save beat"))
                    .clicked()
                    .then(|| ThreadAction::Beat {
                        id: *id,
                        state: *state,
                        note: note.clone(),
                    })
            }
        };
        if let Some(change) = save {
            *action = Some(Request::Threads(
                j.reader.clone(),
                j.route.clone(),
                Some((board.clone(), change)),
            ));
        }
        if ui.small_button("Cancel edit").clicked() {
            self.draft = None;
        }
    }
}

fn revision(ui: &mut egui::Ui, label: &str, link: &DecisionRef) {
    ui.weak(format!(
        "{label} #{} · {}",
        link.id,
        link.revision.chars().take(8).collect::<String>()
    ))
    .on_hover_text(&link.revision);
}

fn decision_picker(ui: &mut egui::Ui, board: &ThreadBoard, decision: &mut Option<DecisionRef>) {
    let selected = board
        .decisions
        .iter()
        .find(|(r, _)| Some(r) == decision.as_ref())
        .map_or("Link a reader decision…", |(_, text)| text.as_str());
    egui::ComboBox::from_id_salt("thread_decision")
        .width(ui.available_width())
        .truncate()
        .selected_text(selected)
        .show_ui(ui, |ui| {
            ui.selectable_value(decision, None, "No linked decision");
            for (r, label) in &board.decisions {
                ui.selectable_value(decision, Some(r.clone()), label);
            }
        });
}

fn field(ui: &mut egui::Ui, text: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
}

fn show_choice(ui: &mut egui::Ui, choice: &qt_novel::ThreadChoice) {
    ui.strong(format!("{} → {}", choice.from_title, choice.to_title))
        .on_hover_text(format!("{} → {}", choice.from, choice.to));
    ui.label(format!("Choice · {}", choice.label));
    if choice.effects.is_empty() {
        ui.weak("No state changes on arrival.");
    } else {
        ui.weak("Current rules · changes on arrival");
        for effect in &choice.effects {
            ui.label(effect);
        }
    }
}
