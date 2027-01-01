//! Author a conditional notebook claim from the actual rendered passage.
use super::*;
use qt_novel::{FactPreview, RouteFact};

#[derive(Default)]
pub(super) struct Editor {
    draft: RouteFact,
    local: bool,
    reveals: qt_novel::FactReveals,
    additional: Vec<qt_novel::DiscoveryRequirement>,
    pub(super) ticket: Option<Arc<FactPreview>>,
}

pub(super) fn panel(
    ui: &mut egui::Ui,
    journey: &Journey,
    editor: &mut Option<Editor>,
    notice: &str,
) -> Option<Request> {
    let mut request = None;
    ui.collapsing("Route fact · author", |ui| {
        if !notice.is_empty() {
            ui.label(notice);
        }
        let Some(edit) = editor else {
            ui.weak("Record a fact from this passage that depends on a discovery.");
            if ui.button("Add route fact").clicked() {
                *editor = Some(Editor::default());
            }
            return;
        };
        if let Some(ticket) = &edit.ticket {
            ui.label(ticket.summary());
            if ui.button("Approve fact").clicked() {
                request = Some(Request::ApproveFact(journey.reader.clone(), ticket.clone()));
            }
            if ui.small_button("Return to draft").clicked() {
                edit.ticket = None;
            }
        } else {
            let draft = &mut edit.draft;
            let id = egui::Id::new(("route-fact", journey.route.current()));
            ui.label("Discovery ID");
            ui.add(
                egui::TextEdit::singleline(&mut draft.flag)
                    .id(id.with("flag"))
                    .desired_width(ui.available_width()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut draft.absent, false, "Present");
                ui.selectable_value(&mut draft.absent, true, "Absent");
            });
            ui.label("Subject");
            ui.add(
                egui::TextEdit::singleline(&mut draft.subject)
                    .id(id.with("subject"))
                    .hint_text("Name or @ID")
                    .desired_width(ui.available_width()),
            );
            ui.label("Fact");
            ui.add(
                egui::TextEdit::multiline(&mut draft.claim)
                    .id(id.with("claim"))
                    .desired_rows(2)
                    .desired_width(ui.available_width()),
            );
            ui.label("Who learns it?");
            ui.checkbox(&mut draft.reader, "Reader");
            ui.add(
                egui::TextEdit::singleline(&mut draft.known_by)
                    .id(id.with("cast"))
                    .hint_text("Characters · @ada, @kit")
                    .desired_width(ui.available_width()),
            );
            ui.checkbox(&mut edit.local, "Only in this passage");
            if edit.local {
                ui.weak("Learned here. The fact stops applying when you leave and is checked again on return.");
            } else if draft.reader {
                destination(ui, journey, "Reader learns", &mut edit.reveals.reader);
            } else {
                edit.reveals.reader = None;
            }
            if !edit.local && !draft.known_by.trim().is_empty() {
                destination(
                    ui,
                    journey,
                    "Characters learn",
                    &mut edit.reveals.characters,
                );
            } else {
                edit.reveals.characters = None;
            }
            additional_conditions(ui, id, &mut edit.additional);
            if !edit.local && (!edit.additional.is_empty() || edit.reveals != qt_novel::FactReveals::default()) {
                ui.weak("All conditions must hold here and when the route reaches the reveal.");
            }
            if ui.button("Review fact").clicked() {
                request = Some(Request::PreviewFact(
                    journey.reader.clone(),
                    journey.route.clone(),
                    Box::new(draft.clone()),
                    (!edit.local).then(|| edit.reveals.clone()),
                    edit.additional.clone(),
                ));
            }
        }
        if ui.small_button("Discard draft").clicked() {
            *editor = None;
        }
    });
    request
}

fn destination(ui: &mut egui::Ui, journey: &Journey, label: &str, selected: &mut Option<String>) {
    ui.label(label);
    let title = selected.as_deref().map_or_else(
        || "Here".to_owned(),
        |scene| {
            journey
                .reader
                .scene_titles()
                .find(|(id, _)| *id == scene)
                .map_or_else(
                    || format!("Missing · {scene}"),
                    |(_, title)| format!("{title} · {scene}"),
                )
        },
    );
    egui::ComboBox::from_id_salt(("reveal", label))
        .width(ui.available_width())
        .selected_text(title)
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, "Here");
            for (id, name) in journey.reader.scene_titles() {
                if id != journey.route.current() {
                    ui.selectable_value(selected, Some(id.to_owned()), format!("{name} · {id}"));
                }
            }
        });
}

fn additional_conditions(
    ui: &mut egui::Ui,
    id: egui::Id,
    rules: &mut Vec<qt_novel::DiscoveryRequirement>,
) {
    let mut remove = None;
    for (i, rule) in rules.iter_mut().enumerate() {
        ui.push_id(id.with(("also", i)), |ui| {
            ui.label(format!("Also require discovery {}", i + 2));
            ui.add(
                egui::TextEdit::singleline(&mut rule.flag)
                    .hint_text("Discovery ID")
                    .desired_width(ui.available_width()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut rule.absent, false, "Present");
                ui.selectable_value(&mut rule.absent, true, "Absent");
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        rules.remove(i);
    }
    if rules.len() < 3 && ui.small_button("Add condition").clicked() {
        rules.push(Default::default());
    }
}
