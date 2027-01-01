//! Use the host's already visible Explorer paths. Never scan folders or
//! automatically include a neighbouring story.
use super::{Files, Reply, TwineSource, loaded, path};
use anyhow::{Context, Result};
use std::path::Path;

#[derive(Default)]
pub(super) struct Picker {
    chosen: Vec<String>,
    input: String,
}

pub(super) enum Action {
    Open(Vec<String>),
    Cancel,
}

fn twee(value: &str) -> bool {
    Path::new(value)
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("twee") || ext.eq_ignore_ascii_case("tw"))
}

impl Picker {
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, files: &Files) -> Option<Action> {
        ui.strong("Combine Twee files");
        ui.weak("Choose files in reading order. Include one StoryTitle and one StoryData across the set.");
        let mut action = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("chosen-twee")
            .max_height(210.)
            .show(ui, |ui| {
                for i in 0..self.chosen.len() {
                    ui.separator();
                    ui.label(format!("{}. {}", i + 1, self.chosen[i]));
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                            self.chosen.swap(i, i - 1);
                        }
                        if ui
                            .add_enabled(i + 1 < self.chosen.len(), egui::Button::new("Down"))
                            .clicked()
                        {
                            self.chosen.swap(i, i + 1);
                        }
                        if ui.button("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                }
            });
        if let Some(i) = remove {
            self.chosen.remove(i);
        }
        ui.separator();
        ui.label("Project files");
        ui.add(
            egui::TextEdit::singleline(&mut self.input)
                .hint_text("Filter or enter a relative path"),
        );
        let filter = self.input.trim();
        let mut add = None;
        if self.chosen.len() < 128 {
            egui::ScrollArea::vertical()
                .id_salt("available-twee")
                .max_height(120.)
                .show(ui, |ui| {
                    for file in files
                        .atlas_paths()
                        .iter()
                        .filter_map(|p| p.to_str())
                        .filter(|p| {
                            twee(p)
                                && p.contains(filter)
                                && p.trim() == *p
                                && !Path::new(p)
                                    .components()
                                    .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
                                && !self.chosen.iter().any(|s| s == p)
                        })
                    {
                        if ui.button(format!("+ {file}")).clicked() {
                            add = Some(file.to_owned());
                        }
                    }
                });
            if twee(filter)
                && !self.chosen.iter().any(|s| s == filter)
                && ui.button("Add typed path").clicked()
            {
                add = Some(filter.to_owned());
            }
        }
        if let Some(name) = add {
            self.chosen.push(name);
            self.input.clear();
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.chosen.len() >= 2,
                    egui::Button::new("Open combined story"),
                )
                .clicked()
            {
                action = Some(Action::Open(self.chosen.clone()));
            }
            if ui.button("Cancel").clicked() {
                action = Some(Action::Cancel);
            }
        });
        action
    }
}

pub(super) fn open(root: &Path, names: Vec<String>) -> Result<Reply> {
    let paths = names
        .iter()
        .map(|name| path(root, name))
        .collect::<Result<Vec<_>>>()?;
    let source = TwineSource::open_parts(&paths)?;
    loaded(
        source,
        paths.into_iter().next().context("No sources selected")?,
    )
}

pub(super) fn list(ui: &mut egui::Ui, root: &Path, source: &TwineSource) {
    ui.strong(format!("{} source files", source.parts().len()));
    egui::ScrollArea::vertical()
        .id_salt("twee-sources")
        .max_height(110.)
        .show(ui, |ui| {
            for (index, file) in source.parts().iter().enumerate() {
                ui.label(format!(
                    "{}. {}",
                    index + 1,
                    file.strip_prefix(root).unwrap_or(file).display()
                ));
            }
        });
}
