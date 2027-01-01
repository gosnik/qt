//! Private, author-reviewed state at an exact Reader arrival.
use super::*;
use qt_novel::story_ledger::{ArrivalReview, Status};

pub(super) enum Action {
    Load(Arc<Reader>, ReadingRoute),
    Stage(Arc<ArrivalReview>, Draft),
    Decide(Arc<ArrivalReview>, usize, Status),
}

impl Action {
    pub(super) fn run(self, root: &Path) -> Result<ArrivalReview> {
        match self {
            Self::Load(reader, route) => ArrivalReview::load(root, &reader, &route),
            Self::Stage(review, draft) => {
                review.stage(root, &draft.property, &draft.value, &draft.quote)
            }
            Self::Decide(review, id, status) => review.decide(root, id, status),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Draft {
    property: String,
    value: String,
    quote: String,
}

#[derive(Default)]
pub(super) struct Panel {
    review: Option<Arc<ArrivalReview>>,
    draft: Option<Draft>,
    page: usize,
}
impl Panel {
    pub(super) fn editing(&self) -> bool {
        self.draft.is_some()
    }
    pub(super) fn show(&mut self, review: Arc<ArrivalReview>) {
        self.review = Some(review);
        self.page = 0;
        self.draft = None;
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        journey: &Journey,
        error: &str,
    ) -> Option<Request> {
        let mut action = None;
        ui.collapsing("Reader memory · author", |ui| {
            ui.weak(
                "Private to this path. Changes stay out of the published story and model requests.",
            );
            if !error.is_empty() {
                ui.label(error);
            }
            if self.draft.is_none()
                && ui
                    .button(if self.review.is_some() {
                        "Reload memory"
                    } else {
                        "Load path memory"
                    })
                    .clicked()
            {
                action = Some(Action::Load(journey.reader.clone(), journey.route.clone()));
            }
            let Some(review) = &self.review else { return };
            if let Some(draft) = &mut self.draft {
                ui.label("What changed?");
                ui.add(
                    egui::TextEdit::singleline(&mut draft.property)
                        .hint_text("Property")
                        .desired_width(ui.available_width()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut draft.value)
                        .hint_text("New value")
                        .desired_width(ui.available_width()),
                );
                ui.label("Quote unique words from this visit");
                egui::ScrollArea::vertical()
                    .id_salt("arrival-prose")
                    .max_height(140.)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(review.prose()).selectable(true));
                    });
                ui.add(
                    egui::TextEdit::multiline(&mut draft.quote)
                        .hint_text("Exact words")
                        .desired_rows(2)
                        .desired_width(ui.available_width()),
                );
                if ui.button("Stage change").clicked() {
                    action = Some(Action::Stage(review.clone(), draft.clone()));
                }
                if ui.small_button("Discard draft").clicked() {
                    self.draft = None;
                }
                return;
            }
            if ui.button("Record a change").clicked() {
                self.draft = Some(Draft::default());
            }
            if review.items().is_empty() {
                ui.weak("No changes recorded on this path.");
            }
            let newest = review.items().iter().rev().collect::<Vec<_>>();
            for item in compare::page(ui, &newest, &mut self.page) {
                ui.push_id(item.id, |ui| {
                    ui.separator();
                    ui.strong(format!("{} · {}", item.property, item.value));
                    let state = if item.stale {
                        "Evidence changed"
                    } else if item.current {
                        "Current"
                    } else {
                        match item.status {
                            Status::Pending => "For review",
                            Status::Approved => "Earlier approval",
                            Status::Dismissed => "Dismissed",
                        }
                    };
                    ui.weak(format!(
                        "#{} · Visit {} · Day {} · {state}",
                        item.id, item.visit, item.day
                    ));
                    if let Some(id) = item.previous {
                        ui.label(format!("Follows change #{id}"));
                    }
                    ui.label(format!("“{}”", item.quote));
                    ui.horizontal_wrapped(|ui| {
                        if item.status == Status::Pending
                            && !item.stale
                            && ui.button("Approve change").clicked()
                        {
                            action =
                                Some(Action::Decide(review.clone(), item.id, Status::Approved));
                        }
                        if item.status != Status::Dismissed
                            && ui
                                .small_button(if item.status == Status::Approved {
                                    "Withdraw approval"
                                } else {
                                    "Dismiss"
                                })
                                .clicked()
                        {
                            action =
                                Some(Action::Decide(review.clone(), item.id, Status::Dismissed));
                        }
                    });
                });
            }
        });
        action.map(|action| Request::Arrival(Box::new(action)))
    }
}
