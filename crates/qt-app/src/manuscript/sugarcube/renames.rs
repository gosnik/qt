//! Explicit identity review before resolving concurrent passage edits.
use super::{Comparison, Draft, Reply, TwineSource};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

pub(super) struct Matches {
    draft: Draft,
    path: PathBuf,
    incoming: Arc<TwineSource>,
    missing: Vec<String>,
    added: Vec<String>,
    pairs: BTreeMap<String, String>,
}

pub(super) enum Action {
    Cancel,
    Compare,
}

impl Matches {
    pub(super) fn begin(draft: Draft, path: PathBuf) -> Result<Reply> {
        let incoming = draft.source.open_revision(&path)?;
        let (missing, added) = draft.source.rename_options(&incoming)?;
        if missing.is_empty() || added.is_empty() {
            return Ok(Reply::Compared(Comparison {
                plan: Arc::new(draft.source.reimport(incoming, &draft.edits)?),
                path,
                decisions: BTreeMap::new(),
            }));
        }
        Ok(Reply::Matching(Self {
            draft,
            path,
            incoming: Arc::new(incoming),
            missing,
            added,
            pairs: BTreeMap::new(),
        }))
    }

    pub(super) fn compare(
        &self,
    ) -> impl FnOnce(&std::path::Path) -> Result<Reply> + Send + 'static {
        let draft = self.draft.clone();
        let reviewed = self.incoming.clone();
        let path = self.path.clone();
        let pairs = self.pairs.clone();
        move |_| {
            let incoming = draft.source.open_revision(&path)?;
            ensure!(
                reviewed.same_disk_revision(&incoming),
                "Incoming source changed. Cancel and compare again."
            );
            let plan = draft
                .source
                .reimport_with_renames(incoming, &draft.edits, &pairs)?;
            Ok(Reply::Compared(Comparison {
                plan: Arc::new(plan),
                path,
                decisions: BTreeMap::new(),
            }))
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, draft: &Draft) -> Option<Action> {
        ui.strong("Match renamed passages");
        ui.weak("Choose a new name only if it is the same passage. Other additions and removals stay separate.");
        let mut ready = true;
        egui::ScrollArea::vertical()
            .id_salt("passage-identity")
            .max_height(270.)
            .show(ui, |ui| {
                for (index, name) in self.missing.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.separator();
                        ui.strong(name);
                        let selected = self.pairs.get(name).cloned();
                        egui::ComboBox::from_id_salt("incoming-name")
                            .selected_text(selected.as_deref().unwrap_or("No match"))
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(selected.is_none(), "No match")
                                    .clicked()
                                {
                                    self.pairs.remove(name);
                                }
                                for target in &self.added {
                                    let taken = self
                                        .pairs
                                        .iter()
                                        .any(|(old, new)| old != name && new == target);
                                    if ui
                                        .add_enabled(
                                            !taken,
                                            egui::Button::selectable(
                                                selected.as_ref() == Some(target),
                                                target,
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.pairs.insert(name.clone(), target.clone());
                                    }
                                }
                            });
                        if let Some(target) = self.pairs.get(name) {
                            excerpt(ui, "Draft", &draft.source, name, draft.edits.get(name));
                            excerpt(ui, "Incoming", &self.incoming, target, None);
                        } else if draft.edits.contains_key(name) {
                            ready = false;
                            ui.weak("Match this passage to keep its local edits, or cancel.");
                        }
                    });
                }
            });
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(ready, egui::Button::new("Review changes"))
                .clicked()
            {
                action = Some(Action::Compare);
            }
            if ui.button("Cancel").clicked() {
                action = Some(Action::Cancel);
            }
        });
        action
    }
}

fn excerpt(
    ui: &mut egui::Ui,
    label: &str,
    source: &TwineSource,
    name: &str,
    edit: Option<&String>,
) {
    let Some(body) = edit.or_else(|| {
        source
            .passages()
            .iter()
            .find(|p| p.name == name)
            .map(|p| &p.body)
    }) else {
        return;
    };
    let mut preview: String = body.chars().take(140).collect();
    if preview.len() < body.len() {
        preview.push('…');
    }
    ui.weak(label);
    ui.label(preview);
}
