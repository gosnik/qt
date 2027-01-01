//! Model playthroughs retain a private cursor. A provider response can never
//! move the live journey or trigger another request.
use super::*;
use qt_novel::{ModelReaction, ModelTurn};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) turn: Option<Arc<ModelTurn>>,
    history: Vec<ModelReaction>,
    next: Option<ReadingRoute>,
}

impl Panel {
    pub(super) fn record(&mut self, mut item: ModelReaction) {
        self.turn = None;
        self.next = item.next.take();
        self.history.push(item);
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        journey: &Journey,
        conversation: &Conversation,
        notice: &str,
    ) -> Option<Request> {
        let mut request = None;
        let help = "A separate reading from this visit. Each turn sends only visited prose, past selections and available choices.";
        ui.collapsing("Model reader · author", |ui| {
            ui.weak(help);
            if !notice.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            if let Some((last, previous)) = self.history.split_last() {
                if !previous.is_empty() {
                    ui.collapsing("Earlier reactions", |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("earlier_reactions")
                            .max_height(175.)
                            .show(ui, |ui| {
                                for item in previous {
                                    reaction(ui, item);
                                    ui.separator();
                                }
                            });
                    });
                }
                reaction(ui, last);
            }
            if let Some(turn) = &self.turn {
                ui.strong(format!("Visit {} · exact request", turn.visit()));
                egui::ScrollArea::vertical()
                    .id_salt(("turn", turn.visit()))
                    .min_scrolled_height(200.)
                    .max_height(200.)
                    .show(ui, |ui| {
                        ui.strong("User");
                        ui.label(turn.prompt());
                        ui.separator();
                        ui.strong("System");
                        ui.label(qt_novel::MODEL_READER_SYSTEM);
                    });
                ui.weak("One request. No tools or chat history.");
                if let Some(model) = conversation.model() {
                    if ui
                        .button(format!("Send turn to {} · {}", model.provider, model.id))
                        .clicked()
                    {
                        request = Some(Request::SendTurn(turn.clone(), model));
                    }
                } else {
                    ui.weak("Choose a model to send a turn.");
                }
            } else if self.history.is_empty() {
                if ui.button("Preview reader turn").clicked() {
                    request = Some(Request::ReaderTurn(
                        journey.reader.clone(),
                        journey.route.clone(),
                    ));
                }
            } else if let Some(next) = &self.next {
                if next.len_steps() >= 64 {
                    ui.weak("Reached the 64-visit limit.");
                } else if ui.button("Preview next turn").clicked() {
                    request = Some(Request::ReaderTurn(journey.reader.clone(), next.clone()));
                }
            } else {
                ui.weak("No onward choices.");
            }
            if (self.turn.is_some() || !self.history.is_empty())
                && ui.small_button("Clear playthrough").clicked()
            {
                *self = Self::default();
            }
        });
        request
    }
}
fn reaction(ui: &mut egui::Ui, item: &ModelReaction) {
    ui.strong(format!("Visit {} · reader reaction", item.visit));
    ui.weak(format!("“{}”", item.quote));
    ui.label(&item.reaction);
    if let Some(label) = &item.choice {
        ui.strong(format!("Chose {label}"));
    }
}
