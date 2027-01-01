//! Project defaults are previewed before filling the local episode draft.
use super::{Binding, Panel, Record, Runtime, Tab, TextEdit, Ui, Update, field};
use qt_runtime::qt_extensions::workbench::publisher::Template;

#[derive(Default)]
pub(super) struct State {
    requested: bool,
    entries: Vec<Template>,
    selected: usize,
    editor: Option<Template>,
}

pub(super) enum Change {
    Loaded(Vec<Template>),
    Saved(Vec<Template>),
    Applied(Box<Record>),
}

fn title(t: &Template) -> String {
    let series = if t.series.is_empty() {
        "Channel defaults"
    } else {
        &t.series
    };
    format!("{series} · {} · v{}", t.channel, t.version())
}

pub(super) fn guidance(ui: &mut Ui, t: &Template) {
    egui::CollapsingHeader::new(format!("Private guidance · {}", title(t)))
        .default_open(true)
        .show(ui, |ui| {
            for (label, value) in [
                ("Tone", &t.tone),
                ("Approved example", &t.example),
                ("Review checklist", &t.checks),
            ] {
                if !value.is_empty() {
                    ui.strong(label);
                    ui.label(value);
                }
            }
        });
}

fn notes(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(
        TextEdit::multiline(value)
            .id_salt(label)
            .desired_width(f32::INFINITY)
            .desired_rows(2),
    );
}

impl Panel {
    pub(super) fn templates_changed(&mut self, result: anyhow::Result<Change>) {
        let state = &mut self.templates;
        match result {
            Err(error) => self.notice = format!("{error:#}"),
            Ok(Change::Loaded(entries)) => state.entries = entries,
            Ok(Change::Saved(entries)) => {
                if let Some(t) = state.editor.take() {
                    state.selected = entries
                        .iter()
                        .position(|item| item.channel == t.channel && item.series == t.series)
                        .unwrap_or_default();
                }
                state.entries = entries;
                self.notice = "Template saved in this project.".into();
            }
            Ok(Change::Applied(record)) => {
                self.draft = *record;
                self.tab = Tab::Metadata;
                self.notice =
                    "Template applied locally. Check the fields and save the draft.".into();
            }
        }
    }

    pub(super) fn templates_ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        prepared: bool,
    ) {
        ui.heading("Channel & series");
        if let Some(t) = &mut self.templates.editor {
            ui.add_enabled_ui(t.version() == 0, |ui| {
                field(ui, "Channel ID", &mut t.channel, "YouTube channel ID");
                field(
                    ui,
                    "Series",
                    &mut t.series,
                    "Leave blank for channel defaults",
                );
            });
            field(ui, "Language", &mut t.language, "Optional · en-GB");
            notes(ui, "Description", &mut t.description);
            field(ui, "Credits", &mut t.credits, "Optional");
            ui.separator();
            ui.strong("Private guidance");
            ui.weak("These notes stay in the project and are excluded from the release.");
            notes(ui, "Tone", &mut t.tone);
            notes(ui, "Approved example", &mut t.example);
            notes(ui, "Review checklist", &mut t.checks);
            if ui.button("Approve for reuse").clicked() {
                let draft = t.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Templates(
                        b.save_template(m, r, draft).map(Change::Saved),
                    ))
                });
            } else if ui.button("Cancel").clicked() {
                self.templates.editor = None;
            }
            return;
        }
        let mut refresh = !self.templates.requested;
        ui.horizontal_wrapped(|ui| {
            if ui.button("New template").clicked() {
                let mut t = Template::new(self.draft.metadata.channel.clone(), String::new());
                t.language.clone_from(&self.draft.metadata.language);
                self.templates.editor = Some(t);
            }
            refresh |= ui.button("Refresh").clicked();
        });
        if refresh && self.pending.is_none() {
            self.templates.requested = true;
            self.job(runtime, binding, |b, m, r| {
                Ok(Update::Templates(b.templates(m, r).map(Change::Loaded)))
            });
            return;
        }
        let state = &mut self.templates;
        let Some(selected) = state.entries.get(state.selected) else {
            ui.weak("Create reusable defaults for this project’s episodes.");
            return;
        };
        egui::ComboBox::from_id_salt("publisher_templates")
            .selected_text(title(selected))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for (i, t) in state.entries.iter().enumerate() {
                    ui.selectable_value(&mut state.selected, i, title(t));
                }
            });
        let t = &state.entries[state.selected];
        ui.label(title(t));
        if ui.small_button("Edit template").clicked() {
            state.editor = Some(t.clone());
        }
        ui.separator();
        for (label, value) in [
            ("Language", &t.language),
            ("Description", &t.description),
            ("Credits", &t.credits),
        ] {
            if !value.is_empty() {
                ui.strong(label);
                ui.label(value);
            }
        }
        guidance(ui, t);
        ui.separator();
        let channel = &self.draft.metadata.channel;
        let t = t.clone();
        if !prepared {
            ui.weak("Prepare a cut in Files to apply these defaults.");
        } else if self.snapshot().is_some() {
            ui.weak("This episode has an upload job.");
        } else if !channel.is_empty() && *channel != t.channel {
            ui.weak("Choose a template for this episode’s channel.");
        } else {
            ui.weak("Keep existing copy and replace private guidance. Review the draft again before upload.");
            if ui.button("Fill empty fields").clicked() {
                let draft = self.draft.clone();
                self.job(runtime, binding, move |b, m, r| {
                    Ok(Update::Templates(
                        b.apply_template(m, r, draft, &t)
                            .map(|record| Change::Applied(Box::new(record))),
                    ))
                });
            }
        }
    }
}
