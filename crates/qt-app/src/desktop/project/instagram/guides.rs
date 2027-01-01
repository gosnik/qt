//! Reusable private editorial guidance. Reuse proposes changes to the working
//! draft only. Publication, saved reviews and copy requests stay independent.
use super::*;
use qt_runtime::qt_extensions::workbench::instagram::guides::Guide;

pub(super) enum Change {
    List(Vec<Guide>),
    Applied(Box<Draft>),
}

#[derive(Default)]
pub(super) struct Library {
    guides: Vec<Guide>,
    editing: Option<Guide>,
    preview: Option<usize>,
}

impl Panel {
    pub(super) fn guide_result(&mut self, result: Change) {
        match result {
            Change::List(guides) => {
                self.guides = Some(Library {
                    guides,
                    ..Default::default()
                });
            }
            Change::Applied(draft) => {
                if self.draft != *draft {
                    self.draft = *draft;
                    self.preview = None;
                    self.assistance = Default::default();
                    self.message =
                        "Guide applied to the draft. Save and review your changes.".into();
                } else {
                    self.message = "No blank fields to fill.".into();
                }
                self.guides = None;
            }
        }
    }

    pub(super) fn guide_ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        ui.heading("Campaign guides");
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let Some(library) = &mut self.guides else {
            return;
        };
        let mut save = None;
        let mut apply = None;
        let mut back = false;
        let mut cancel = false;
        egui::ScrollArea::vertical()
            .id_salt((
                "campaign-guides",
                library.editing.is_some(),
                library.preview,
            ))
            .show(ui, |ui| {
                if let Some(guide) = &mut library.editing {
                    ui.strong(format!("{} · private guide", guide.account));
                    edit(ui, guide, &self.draft);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Save guide").clicked() {
                            save = Some(guide.clone());
                        }
                        cancel = ui.button("Cancel edits").clicked();
                    });
                } else if let Some(index) = library.preview {
                    let guide = &library.guides[index];
                    let changes = preview(ui, guide, &self.draft);
                    if ui
                        .add_enabled(changes, egui::Button::new("Fill blank fields"))
                        .clicked()
                    {
                        apply = Some((guide.clone(), false));
                    }
                    if layout_preview(ui, guide, &self.draft) {
                        apply = Some((guide.clone(), true));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Edit guide").clicked() {
                            library.editing = Some(guide.clone());
                        }
                        if ui.button("All guides").clicked() {
                            library.preview = None;
                        }
                    });
                } else {
                    back = ui.button("Back to carousel").clicked();
                    library.list(ui, &self.draft);
                }
            });
        if cancel {
            library.editing = None;
            self.message.clear();
        } else if back {
            self.message.clear();
            self.guides = None;
        } else if let Some(guide) = save {
            self.job(ui, runtime, binding, move |b, m, r| {
                Ok(Update::Guides(Change::List(b.save_guide(m, r, guide)?)))
            });
        } else if let Some((guide, layout)) = apply {
            let mut working = self.saved.clone();
            working.draft = self.draft.clone();
            self.job(ui, runtime, binding, move |b, m, r| {
                let updated = if layout {
                    b.apply_layout(m, r, working, &guide)?
                } else {
                    b.apply_guide(m, r, working, &guide)?
                };
                Ok(Update::Guides(Change::Applied(Box::new(updated.draft))))
            });
        }
    }
}

impl Library {
    fn list(&mut self, ui: &mut Ui, draft: &Draft) {
        let account = draft.account.as_str();
        if account.is_empty() || account.trim() != account {
            ui.label("Enter a destination without surrounding spaces to see its guides.");
            return;
        }
        ui.label(format!("{} · unverified destination", account));
        ui.weak("Start with the current brief and card purposes. Photos, captions and approvals stay with the carousel.");
        if ui.button("New guide").clicked() {
            let mut guide = Guide::new(account.to_owned(), String::new());
            guide.brief.clone_from(&draft.brief);
            guide.purposes = std::array::from_fn(|i| draft.cards[i].purpose.clone());
            self.editing = Some(guide);
        }
        for (i, guide) in self
            .guides
            .iter()
            .enumerate()
            .filter(|(_, g)| g.account == account)
        {
            ui.separator();
            ui.strong(&guide.name);
            if !guide.voice.is_empty() {
                ui.label(&guide.voice);
            }
            if ui.button(format!("Preview · {}", guide.name)).clicked() {
                self.preview = Some(i);
            }
        }
    }
}

fn edit(ui: &mut Ui, guide: &mut Guide, draft: &Draft) {
    if guide.version() == 0 {
        field(ui, "Guide name", &mut guide.name, "Launch week");
    } else {
        ui.label(format!("{} · v{}", guide.name, guide.version()));
    }
    field(
        ui,
        "Brief template",
        &mut guide.brief,
        "What should readers take away?",
    );
    field(ui, "Voice", &mut guide.voice, "Voice and language to use");
    field(
        ui,
        "Visual direction",
        &mut guide.visual,
        "Colour, composition and rhythm",
    );
    for (i, purpose) in guide.purposes.iter_mut().enumerate() {
        field(
            ui,
            &format!("Card {} purpose", i + 1),
            purpose,
            "Optional role in the sequence",
        );
    }
    let current = positions(draft);
    if let Some(saved) = guide.layout {
        ui.strong("Square crop layout");
        for (i, position) in saved.iter().enumerate() {
            ui.label(format!("Card {} · {}", i + 1, describe(*position)));
        }
        if saved != current && ui.button("Replace with current crops").clicked() {
            guide.layout = Some(current);
        }
        if ui.button("Remove layout").clicked() {
            guide.layout = None;
        }
    } else if ui.button("Include current crops").clicked() {
        guide.layout = Some(current);
    }
    ui.weak("Saving a guide leaves this carousel unchanged.");
}

fn preview(ui: &mut Ui, guide: &Guide, draft: &Draft) -> bool {
    ui.strong(format!("{} · v{}", guide.name, guide.version()));
    ui.label(&guide.account);
    for (label, text) in [("Voice", &guide.voice), ("Visual direction", &guide.visual)] {
        if !text.is_empty() {
            ui.weak(label);
            ui.label(text);
        }
    }
    ui.separator();
    ui.strong("Proposed changes");
    let mut changes = false;
    let mut proposed = |label: &str, current: &str, value: &str| {
        if current.trim().is_empty() && !value.trim().is_empty() {
            ui.weak(label);
            ui.label(value);
            changes = true;
        } else if !value.trim().is_empty() {
            ui.collapsing(format!("{label} · keep existing text"), |ui| {
                ui.label(current);
                ui.weak("Template");
                ui.label(value);
            });
        }
    };
    proposed("Brief", &draft.brief, &guide.brief);
    for (i, (card, purpose)) in draft.cards.iter().zip(&guide.purposes).enumerate() {
        proposed(&format!("Card {} purpose", i + 1), &card.purpose, purpose);
    }
    if !changes {
        ui.weak("All suggested fields already have text.");
    }
    ui.weak("Voice and visual direction stay private. Review the brief and selected image descriptions before requesting copy suggestions.");
    changes
}

fn positions(draft: &Draft) -> [(u16, u16); 3] {
    draft.cards.each_ref().map(|card| (card.x, card.y))
}

fn describe((x, y): (u16, u16)) -> String {
    format!(
        "{:.1}% across, {:.1}% down",
        f32::from(x) / 10.,
        f32::from(y) / 10.
    )
}

fn layout_preview(ui: &mut Ui, guide: &Guide, draft: &Draft) -> bool {
    let Some(saved) = guide.layout else {
        return false;
    };
    let current = positions(draft);
    ui.separator();
    ui.strong("Square crop layout");
    ui.weak("Only the longer side of each photo moves. Preview all three photos before review.");
    for (i, (from, to)) in current.into_iter().zip(saved).enumerate() {
        ui.label(format!("Card {} · {}", i + 1, describe(from)));
        if from != to {
            ui.label(format!("→ {}", describe(to)));
        }
    }
    if saved == current {
        ui.weak("These crops already match.");
        return false;
    }
    ui.button("Apply crop layout").clicked()
}
