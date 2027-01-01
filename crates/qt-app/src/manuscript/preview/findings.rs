//! Keep model advice separate from each author's explicit decision.
use super::Request;
use qt_novel::{ReviewDecision, ReviewedFinding};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Findings {
    items: Vec<Arc<ReviewedFinding>>,
    draft: Option<Draft>,
}

#[derive(Default)]
struct Draft {
    index: usize,
    relationship: bool,
    fields: [String; 3],
}

impl Findings {
    pub(super) fn new(items: Vec<ReviewedFinding>) -> Self {
        Self {
            items: items.into_iter().map(Arc::new).collect(),
            draft: None,
        }
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        proposals: bool,
        replace: bool,
    ) -> Option<Request> {
        let mut dismiss = None;
        let mut request = None;
        for (index, item) in self.items.iter().enumerate() {
            ui.push_id(Arc::as_ptr(item), |ui| {
                ui.separator();
                ui.label(item.report());
                if let Some(after) = item.replacement() {
                    ui.strong("Suggested replacement");
                    if after.is_empty() {
                        ui.label("Delete the cited passage");
                    } else {
                        ui.label(after);
                    }
                    if replace && ui.button("Approve passage replacement").clicked() {
                        request = Some(Request::Decide(item.clone(), ReviewDecision::Replace));
                    }
                }
                let mut opened = false;
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Dismiss").clicked() {
                        dismiss = Some(index);
                    }
                    if proposals {
                        for (label, relationship) in
                            [("Propose fact", false), ("Propose relationship", true)]
                        {
                            if ui.button(label).clicked() {
                                opened = true;
                                self.draft = Some(Draft {
                                    index,
                                    relationship,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                });
                if proposals
                    && let Some(draft) = &mut self.draft
                    && draft.index == index
                {
                    let labels = if draft.relationship {
                        ["From · character ID", "Relationship", "To · character ID"]
                    } else {
                        ["Subject", "Attribute", "Claim"]
                    };
                    for (label, value) in labels.into_iter().zip(&mut draft.fields) {
                        let title = ui.label(label);
                        let response = ui.text_edit_singleline(value);
                        let response = response.labelled_by(title.id);
                        if opened {
                            response.request_focus();
                            opened = false;
                        }
                    }
                    ui.weak("Includes the cited passage. Approve separately in the story bible.");
                    if ui
                        .add_enabled(
                            draft.fields.iter().all(|v| !v.trim().is_empty()),
                            egui::Button::new("Queue proposal"),
                        )
                        .clicked()
                    {
                        let [a, b, c] = draft.fields.clone().map(|s| s.trim().to_owned());
                        let decision = if draft.relationship {
                            ReviewDecision::Relationship {
                                from: a,
                                label: b,
                                to: c,
                            }
                        } else {
                            ReviewDecision::Fact {
                                subject: a,
                                attribute: b,
                                claim: c,
                            }
                        };
                        request = Some(Request::Decide(item.clone(), decision));
                    }
                    if ui.small_button("Cancel proposal").clicked() {
                        self.draft = None;
                    }
                }
            });
        }
        if let Some(index) = dismiss {
            self.items.remove(index);
            if let Some(draft) = &mut self.draft {
                match draft.index.cmp(&index) {
                    std::cmp::Ordering::Equal => self.draft = None,
                    std::cmp::Ordering::Greater => draft.index -= 1,
                    std::cmp::Ordering::Less => {}
                }
            }
        }
        request
    }
}
