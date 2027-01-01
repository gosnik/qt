//! Keep a private snapshot of both ends until the user confirms the review.
use super::{Memory, Response, Runtime, dash, rv};
use qt_memory::{
    manage::{self, UpdateRequest},
    model::{MemoryEntry, MemoryStatus, MemoryType},
};

pub(super) struct Editor {
    original: MemoryEntry,
    request: UpdateRequest,
    add: String,
    supersede: bool,
    replacement: Option<MemoryEntry>,
    reviewing: bool,
}

fn eligible(entry: &MemoryEntry) -> bool {
    !manage::terminal(entry.status) && !dash::requires_dream_review(entry)
}

impl Editor {
    fn new(entry: &MemoryEntry) -> Self {
        Self {
            original: entry.clone(),
            request: UpdateRequest {
                id: entry.id.clone(),
                actor: "user:desktop".into(),
                content: Some(entry.content.clone()),
                memory_type: Some(entry.memory_type),
                confidence: Some(entry.confidence),
                ..Default::default()
            },
            add: String::new(),
            supersede: false,
            replacement: None,
            reviewing: false,
        }
    }

    fn changes(&self) -> UpdateRequest {
        let mut change = self.request.clone();
        change.content = change.content.filter(|v| *v != self.original.content);
        change.memory_type = change
            .memory_type
            .filter(|v| *v != self.original.memory_type);
        change.confidence = change.confidence.filter(|v| *v != self.original.confidence);
        change.add_tags = self
            .add
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty() && !self.original.tags.iter().any(|old| old == t))
            .map(str::to_owned)
            .collect();
        change.reason = change.reason.trim().to_owned();
        change
    }

    fn edit(&mut self, ui: &mut egui::Ui, entries: &[MemoryEntry]) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.supersede, false, "Edit memory");
            ui.selectable_value(&mut self.supersede, true, "Supersede");
        });
        if self.supersede {
            ui.label("Choose a replacement from these results");
            let mut count = 0;
            egui::ScrollArea::vertical()
                .id_salt("replacement")
                .max_height(150.)
                .show(ui, |ui| {
                    for entry in entries.iter().filter(|e| {
                        e.scope == self.original.scope && e.id != self.original.id && eligible(e)
                    }) {
                        count += 1;
                        if ui
                            .selectable_label(
                                self.replacement.as_ref() == Some(entry),
                                rv::text_excerpt(&entry.content, 90),
                            )
                            .on_hover_text(&entry.id)
                            .clicked()
                        {
                            self.replacement = Some(entry.clone());
                        }
                    }
                });
            if count == 0 {
                ui.small("Clear the search or save another memory in this working tree first.");
            }
        } else {
            let req = &mut self.request;
            if matches!(
                self.original.status,
                MemoryStatus::Candidate | MemoryStatus::Hypothesis
            ) {
                ui.label("Content");
                ui.text_edit_multiline(req.content.as_mut().unwrap());
                let kind = req.memory_type.as_mut().unwrap();
                egui::ComboBox::from_label("Type")
                    .selected_text(kind.as_str())
                    .show_ui(ui, |ui| {
                        for &ty in MemoryType::ALL {
                            if !matches!(ty, MemoryType::Dream | MemoryType::Research) {
                                ui.selectable_value(kind, ty, ty.as_str());
                            }
                        }
                    });
            } else {
                ui.small("To change approved wording or type, supersede this memory.");
            }
            ui.add(
                egui::Slider::new(req.confidence.as_mut().unwrap(), 0.0..=1.0)
                    .text("Confidence")
                    .smart_aim(false),
            );
            for tag in self.original.tags.iter().filter(|t| !manage::reserved(t)) {
                let mut remove = req.remove_tags.contains(tag);
                if ui.checkbox(&mut remove, format!("Remove {tag}")).changed() {
                    if remove {
                        req.remove_tags.push(tag.clone());
                    } else {
                        req.remove_tags.retain(|t| t != tag);
                    }
                }
            }
            ui.label("Add tags, separated by commas");
            ui.text_edit_singleline(&mut self.add);
        }
        ui.label("Reason for the record");
        ui.text_edit_singleline(&mut self.request.reason);
        let diff = self.changes();
        let valid = if self.supersede {
            self.replacement.is_some()
        } else {
            (diff.content.is_some()
                || diff.memory_type.is_some()
                || diff.confidence.is_some()
                || !diff.add_tags.is_empty()
                || !diff.remove_tags.is_empty())
                && diff.content.as_ref().is_none_or(|s| !s.trim().is_empty())
                && !diff.add_tags.iter().any(|t| manage::reserved(t))
        };
        if ui
            .add_enabled(
                valid && !diff.reason.is_empty(),
                egui::Button::new("Review change"),
            )
            .clicked()
        {
            self.reviewing = true;
        }
    }

    fn review(&self, ui: &mut egui::Ui, diff: &UpdateRequest) {
        ui.strong("Review memory change");
        if self.supersede {
            if let Some(next) = &self.replacement {
                ui.label(format!("Supersede with {}\n{}", next.id, next.content));
            }
        } else {
            if let Some(content) = &diff.content {
                ui.label(format!("New wording\n{content}"));
            }
            if let Some(kind) = diff.memory_type {
                ui.label(format!(
                    "Type  {} → {}",
                    self.original.memory_type.as_str(),
                    kind.as_str()
                ));
            }
            if let Some(confidence) = diff.confidence {
                ui.label(format!(
                    "Confidence  {} → {confidence}",
                    self.original.confidence
                ));
            }
            for tag in &diff.add_tags {
                ui.label(format!("Add tag  {tag}"));
            }
            for tag in &diff.remove_tags {
                ui.label(format!("Remove tag  {tag}"));
            }
        }
        ui.label(format!("Reason  {}", diff.reason));
    }
}

impl Memory {
    pub(super) fn management(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        let Some(editor) = &mut self.management else {
            return;
        };
        ui.strong(&editor.original.id);
        ui.label(&editor.original.content);
        if ui.button("Cancel").clicked() {
            self.management = None;
            return;
        }
        if !editor.reviewing {
            editor.edit(ui, &self.memories);
            return;
        }
        let diff = editor.changes();
        editor.review(ui, &diff);
        if ui.button("Back to edit").clicked() {
            editor.reviewing = false;
        }
        if ui.button("Confirm change").clicked() {
            let original = editor.original.clone();
            let next = editor.replacement.clone().filter(|_| editor.supersede);
            self.task(runtime, move |memory| {
                let result = if let Some(next) = next {
                    manage::supersede_reviewed(memory, &original, &next, &diff.reason, &diff.actor)
                } else {
                    manage::update_reviewed(memory, &diff, &original)
                };
                Response::Managed(result.map(|_| ()).map_err(|e| e.to_string()))
            });
        }
    }

    pub(super) fn manage_button(&mut self, ui: &mut egui::Ui, runtime: &Runtime) {
        if let Some(detail) = &self.memory_detail
            && eligible(&detail.entry)
            && runtime
                .memory()
                .is_some_and(|m| m.runtime().scope() == detail.entry.scope)
            && ui.button("Edit or supersede").clicked()
        {
            self.management = Some(Editor::new(&detail.entry));
        }
    }
}
