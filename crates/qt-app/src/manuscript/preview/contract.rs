//! Private passage expectations, edited separately from prose and review.
use super::*;
use qt_novel::{ContractCheck, ContractReview, PassageContract};
use std::collections::BTreeSet;

#[derive(Clone, Default, PartialEq, Eq)]
struct Fields {
    pov: String,
    tone: String,
    objective: String,
    requires: String,
    forbids: String,
    outcomes: String,
    choices: String,
    emotions: Vec<qt_novel::EmotionRule>,
}

impl Fields {
    fn from_saved(review: &ContractReview) -> Self {
        let Some(c) = &review.contract else {
            return Self::default();
        };
        let join = |set: &BTreeSet<String>, separator: &str| {
            set.iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(separator)
        };
        Self {
            emotions: c.emotions.clone(),
            pov: c.pov.clone(),
            tone: c.tone.clone(),
            objective: c.objective.clone(),
            requires: join(&c.requires, ", "),
            forbids: join(&c.forbids, ", "),
            outcomes: join(&c.outcomes, ", "),
            choices: join(&c.choices, "\n"),
        }
    }
    fn draft(&self) -> PassageContract {
        let flags = |s: &str| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        PassageContract {
            emotions: self
                .emotions
                .iter()
                .map(|rule| qt_novel::EmotionRule {
                    character: rule.character.trim().to_owned(),
                    entry: rule.entry.trim().to_owned(),
                    exit: rule.exit.trim().to_owned(),
                })
                .collect(),
            pov: self.pov.clone(),
            tone: self.tone.clone(),
            objective: self.objective.clone(),
            requires: flags(&self.requires),
            forbids: flags(&self.forbids),
            outcomes: flags(&self.outcomes),
            choices: self
                .choices
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }
}

pub(super) struct Editor {
    saved: Box<ContractReview>,
    original: Fields,
    fields: Fields,
    confirm: bool,
    index: usize,
}

impl Editor {
    pub(super) fn new(saved: Box<ContractReview>) -> Self {
        let original = Fields::from_saved(&saved);
        Self {
            fields: original.clone(),
            original,
            index: saved.checks.len().saturating_sub(1),
            saved,
            confirm: false,
        }
    }
    pub(super) fn dirty(&self) -> bool {
        self.fields != self.original
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, journey: &Journey) -> Option<Request> {
        let mut request = None;
        let save = |draft| {
            Request::SaveContract(
                journey.reader.clone(),
                journey.route.clone(),
                self.saved.pin(),
                draft,
            )
        };
        ui.weak("Private guidance · review against the prose yourself.");
        let id = egui::Id::new(("passage-contract", journey.route.current()));
        let f = &mut self.fields;
        for (label, value) in [("Point of view", &mut f.pov), ("Tone", &mut f.tone)] {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .id(id.with(label))
                    .desired_width(ui.available_width()),
            );
        }
        ui.label("Objective");
        ui.add(
            egui::TextEdit::multiline(&mut f.objective)
                .id(id.with("objective"))
                .desired_rows(2)
                .desired_width(ui.available_width()),
        );
        ui.weak(
            "Discovery IDs, separated by commas. For items, use the ID shown in Reader inventory.",
        );
        for (label, value) in [
            ("Required before entry", &mut f.requires),
            ("Forbidden through this scene", &mut f.forbids),
            ("Required by scene end", &mut f.outcomes),
        ] {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .id(id.with(label))
                    .desired_width(ui.available_width()),
            );
        }
        ui.label("Expected choices · one label per line");
        ui.add(
            egui::TextEdit::multiline(&mut f.choices)
                .id(id.with("choices"))
                .desired_rows(2)
                .desired_width(ui.available_width()),
        );
        ui.collapsing("Character feelings", |ui| {
            ui.weak("Use the same name and feeling across scenes. Leave entry blank to skip the check, or exit blank to carry the last feeling forward.");
            let mut remove = None;
            for (i, rule) in f.emotions.iter_mut().enumerate() {
                ui.push_id(id.with(("emotion", i)), |ui| {
                    for (hint, text) in [
                        ("Character name", &mut rule.character),
                        ("Expected on entry", &mut rule.entry),
                        ("Feeling on exit", &mut rule.exit),
                    ] {
                        ui.label(hint);
                        ui.add(egui::TextEdit::singleline(text).id_salt(hint).desired_width(ui.available_width()));
                    }
                    if ui.small_button("Remove character").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                f.emotions.remove(i);
            }
            if f.emotions.len() < 16 && ui.button("Add character").clicked() {
                f.emotions.push(qt_novel::EmotionRule {
                    character: String::new(), entry: String::new(), exit: String::new(),
                });
            }
        });
        if self.dirty() {
            self.confirm = false;
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save and check").clicked() {
                    request = Some(save(Some(Box::new(self.fields.draft()))));
                }
                if ui.button("Discard edits").clicked() {
                    self.fields.clone_from(&self.original);
                }
            });
        } else {
            checks(ui, "This path", &self.saved.checks, &mut self.index);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Reload contract").clicked() {
                    request = Some(Request::Contract(
                        journey.reader.clone(),
                        journey.route.clone(),
                    ));
                }
                if self.saved.contract.is_some() {
                    if self.confirm {
                        if ui.small_button("Confirm removal").clicked() {
                            request = Some(save(None));
                        }
                        if ui.small_button("Cancel").clicked() {
                            self.confirm = false;
                        }
                    } else if ui.small_button("Remove contract").clicked() {
                        self.confirm = true;
                    }
                }
            });
        }
        request
    }
}

pub(super) fn checks(ui: &mut egui::Ui, name: &str, checks: &[ContractCheck], index: &mut usize) {
    if checks.is_empty() {
        return;
    }
    *index = (*index).min(checks.len() - 1);
    if checks.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*index > 0, egui::Button::new("Earlier"))
                .clicked()
            {
                *index -= 1;
            }
            if ui
                .add_enabled(*index + 1 < checks.len(), egui::Button::new("Later"))
                .clicked()
            {
                *index += 1;
            }
        });
    }
    show_check(ui, name, &checks[*index]);
}

pub(super) fn show_check(ui: &mut egui::Ui, name: &str, check: &ContractCheck) {
    let title = format!("{name} · visit {}", check.visit);
    if !check.has_rules {
        ui.weak(format!("{title} · guidance only"));
    } else if check.satisfied() {
        ui.colored_label(ui.visuals().hyperlink_color, format!("{title} · rules met"));
    } else {
        ui.colored_label(ui.visuals().warn_fg_color, title);
        for (label, items) in [
            ("Missing on entry", &check.missing),
            ("Forbidden", &check.forbidden),
            ("Missing at end", &check.unmet),
            ("Unavailable choice", &check.unavailable),
        ] {
            if !items.is_empty() {
                ui.label(format!("{label} · {}", items.join(", ")));
            }
        }
        if !check.evidence.is_empty() {
            ui.strong("Discovery and item history");
            for line in &check.evidence {
                ui.label(line);
            }
            ui.weak("These rules track the reader’s path. Check the prose for what each character knows or carries.");
        }
    }
    for feeling in &check.emotions {
        ui.strong(&feeling.character);
        if !feeling.expected.is_empty() {
            let expected = &feeling.expected;
            match (&feeling.actual, feeling.from_visit) {
                (Some(value), Some(visit)) if value == expected => {
                    ui.label(format!("Matches {value} from visit {visit}."));
                }
                (Some(value), Some(visit)) => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Expected {expected}. Last recorded {value} at visit {visit}."),
                    );
                }
                _ => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Expected {expected}. No earlier feeling recorded."),
                    );
                }
            }
        }
        if !feeling.exit.is_empty() {
            ui.label(format!("Leaves feeling {}", feeling.exit));
        }
    }
}
