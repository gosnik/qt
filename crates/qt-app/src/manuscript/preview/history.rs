use super::*;

pub(super) struct History {
    index: usize,
    pages: Vec<VisitDetail>,
}

struct VisitDetail {
    title: String,
    text: String,
}

impl History {
    pub(super) fn load(reader: &Reader, route: &ReadingRoute) -> Result<Self> {
        use std::fmt::Write;
        let history = route.history(reader)?;
        let titles: std::collections::BTreeMap<_, _> = reader.scene_titles().collect();
        let mut pages = Vec::with_capacity(history.len());
        let mut remaining = 4 * 1024 * 1024usize;
        for (index, visit) in history.iter().enumerate() {
            let mut text = String::new();
            if let Some(previous) = index.checked_sub(1).and_then(|i| history[i].chosen) {
                writeln!(text, "Arrived via {}", previous.label)?;
            }
            for effect in &visit.effects {
                writeln!(text, "{effect}")?;
            }
            for action in &visit.offered {
                let status = if Some(*action) == visit.chosen {
                    "Chose"
                } else {
                    "Offered"
                };
                let destination = titles.get(action.to).copied().unwrap_or(action.to);
                ensure!(
                    text.len() + destination.len() + action.label.len() <= 64 * 1024,
                    "Too many choices to display."
                );
                writeln!(text, "{status} · {} → {}", action.label, destination)?;
            }
            if visit.offered.is_empty() {
                text.push_str("No available choices.");
            }
            ensure!(
                text.len() <= 64 * 1024,
                "This visit has too many details to display."
            );
            let title = titles.get(visit.scene).copied().unwrap_or(visit.scene);
            remaining = remaining
                .checked_sub(title.len() + text.len())
                .context("Visit history exceeds 4 MiB.")?;
            pages.push(VisitDetail {
                title: title.to_owned(),
                text,
            });
        }
        Ok(Self {
            index: route.len_steps(),
            pages,
        })
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Visit {} of {}", self.index + 1, self.pages.len()));
                if ui
                    .add_enabled(self.index > 0, egui::Button::new("Earlier"))
                    .clicked()
                {
                    self.index = self.index.saturating_sub(1);
                }
                if ui
                    .add_enabled(
                        self.index + 1 < self.pages.len(),
                        egui::Button::new("Later"),
                    )
                    .clicked()
                {
                    self.index += 1;
                }
            });
            let detail = &self.pages[self.index];
            ui.strong(&detail.title);
            ui.label(detail.text.trim_end());
        });
    }
}
