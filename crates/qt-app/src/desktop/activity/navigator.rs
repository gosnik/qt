//! Project navigation and the operational Portfolio view use the exact
//! projection already built for the dock. Peeking never opens a runtime.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Running,
    Attention,
    Ready,
}

impl Filter {
    fn includes(self, status: &ActivityStatus) -> bool {
        use ActivityStatus::*;
        match self {
            Self::All => true,
            Self::Running => matches!(status, Running | RemoteRun | WorkerActive),
            Self::Attention => status.needs_attention(),
            Self::Ready => matches!(status, Done | Recovered(RunOutcome::Completed)),
        }
    }
}

#[derive(Default)]
pub(in crate::desktop) struct Atlas {
    filter: Filter,
}

impl Atlas {
    pub(in crate::desktop) fn filters(
        &mut self,
        ui: &mut egui::Ui,
        projection: &ActivityProjection,
    ) -> bool {
        let before = self.filter;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Mission Atlas");
            ui.separator();
            ui.selectable_value(&mut self.filter, Filter::All, "All projects");
            for (filter, label) in [
                (Filter::Running, "Running"),
                (Filter::Attention, "Needs attention"),
                (Filter::Ready, "Ready"),
            ] {
                let count = projection
                    .portfolio()
                    .filter(|item| filter.includes(&item.status))
                    .count();
                ui.selectable_value(&mut self.filter, filter, format!("{label}  {count}"));
            }
        });
        before != self.filter
    }

    pub(in crate::desktop) fn includes(&self, item: &ActivityItem) -> bool {
        self.filter.includes(&item.status)
    }

    pub(in crate::desktop) fn all(&self) -> bool {
        self.filter == Filter::All
    }
}

pub(in crate::desktop) struct Compass<'a> {
    pub(in crate::desktop) projects: &'a [Project],
    pub(in crate::desktop) projection: &'a ActivityProjection,
    pub(in crate::desktop) activity: &'a mut Activity,
}

impl Compass<'_> {
    pub(in crate::desktop) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        current: &std::path::Path,
        search: &mut String,
        action: &mut Option<Action>,
    ) {
        ui.add(
            egui::TextEdit::singleline(search)
                .desired_width(f32::INFINITY)
                .hint_text("Filter projects…"),
        );
        if ui.link("Mission Atlas   F6").clicked() {
            *action = Some(Action::Visit(Page::Portfolio));
        }
        let query = search.trim().to_lowercase();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut found = false;
            for project in self.projects {
                if !query.is_empty()
                    && !project.name.to_lowercase().contains(&query)
                    && !project
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query)
                {
                    continue;
                }
                found = true;
                ui.push_id(&project.path, |ui| {
                    ui.separator();
                    if ui
                        .add(
                            egui::Button::selectable(
                                project.path == current,
                                RichText::new(&project.name).strong(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(project.path.display().to_string())
                        .clicked()
                    {
                        *action = Some(Action::Open(project.path.clone()));
                    }
                    for item in self.projection.for_project(&project.path) {
                        let label = format!("{}  ·  {}", item.status.label(), item.activity_name);
                        let mut text = RichText::new(label);
                        if item.status.needs_attention() {
                            text = text.color(ui.visuals().warn_fg_color);
                        }
                        let button = ui
                            .add(egui::Button::new(text).frame(false).truncate())
                            .on_hover_text(format!("Peek at {}", item.label()));
                        if button.clicked() {
                            self.activity.peek_item(item, Some(button.id));
                        }
                    }
                });
            }
            if !found {
                ui.weak("No matching projects");
            }
        });
    }
}
