use super::*;

impl Desktop {
    pub(in crate::desktop) fn inspector(
        &mut self,
        ui: &mut egui::Ui,
        projection: &activity::ActivityProjection,
        action: &mut Option<Action>,
    ) {
        let path = &if self.history.current() == &Page::Portfolio {
            self.map
                .selected
                .as_ref()
                .unwrap_or(&self.work[self.current].root)
        } else {
            &self.work[self.current].root
        }
        .clone();
        ui.horizontal(|ui| {
            ui.heading("Inspector");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Hide inspector")
                    .clicked()
                {
                    self.map.inspector = false;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt(path).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(p) = self.projects.rows.iter().find(|p| &p.path == path) {
                ui.strong(&p.name);
            }
            ui.add(
                egui::Label::new(egui::RichText::new(path.display().to_string()).weak()).truncate(),
            )
            .on_hover_text(path.display().to_string());
            ui.add_space(10.);
            if self.work.iter().any(|w| &w.root == path && !self.projects.matches_workspace(path, w.identity.as_deref())) {
                ui.label("The project folder changed. Open the replacement in another window to keep the previous draft separate.");
                return;
            }
            if let Some(w) = self.work.iter().find(|w| &w.root == path)
                && !w.runtime.engine().is_ssh_project()
                && (self.history.current() != &Page::Portfolio || self.map.state.lens == Lens::Resources
                    || w.runtime.subagents().budget().snapshot().limit.is_some())
            {
                ui.push_id(&w.root, |ui| capacity(ui, w));
                ui.separator();
            }
            ui.strong("Activity");
            let mut count = 0;
            for item in projection.for_project(path) {
                let label = if item.status.needs_attention() {
                    format!("●  {}", item.label())
                } else {
                    item.label()
                };
                let peek = ui
                    .add_sized(
                        [ui.available_width(), 28.],
                        egui::Button::new(&label).truncate(),
                    )
                    .on_hover_text(&label);
                if peek.clicked() {
                    self.activity.peek_item(item, Some(peek.id));
                }
                count += 1;
            }
            if count == 0 {
                ui.weak("No recent activity");
            }
            ui.add_space(10.);
            ui.separator();
            let Some(w) = self.work.iter_mut().find(|w| &w.root == path) else {
                if ui.button("Enter project").clicked() {
                    *action = Some(Action::Open(path.clone()));
                }
                return;
            };
            ui.strong("Workspace");
            let local = !w.runtime.engine().is_ssh_project();
            if local {
                for (pane, title, id) in Pane::contributions(&w.workbench.registration) {
                    if ui.button(title).on_hover_text(id).clicked() {
                        w.layouts.show(pane);
                        *action = Some(Action::Open(path.clone()));
                    }
                }
                if ui
                    .button("Open together")
                    .on_hover_text("Combine the editor and registered views in a separate layout")
                    .clicked()
                {
                    w.layouts
                        .combine(&w.workbench.registration);
                    *action = Some(Action::Open(path.clone()));
                }
            }
            ui.add_space(8.);
            ui.strong("Tools");
            ui.horizontal_wrapped(|ui| {
                for pane in [
                    Pane::Editor,
                    Pane::Assistant,
                    Pane::Workers,
                    Pane::Manuscript,
                    Pane::Kinematics,
                    Pane::View(crate::views::Kind::Timeline, 1),
                ] {
                    if ui.button(pane.title()).clicked() {
                        w.layouts.show(pane);
                        *action = Some(Action::Open(path.clone()));
                    }
                }
            });
        });
    }
}

fn capacity(ui: &mut egui::Ui, work: &Workspace) {
    let budget = work.runtime.subagents().budget();
    let state = budget.snapshot();
    ui.strong("Subagent slots");
    ui.label(format!(
        "{} in use  ·  {} waiting",
        state.used, state.waiting
    ));
    let mut limit = state.limit;
    let label = match limit {
        None => "Existing limits".to_owned(),
        Some(0) => "New launches on hold".to_owned(),
        Some(1) => "1 slot".to_owned(),
        Some(n) => format!("{n} slots"),
    };
    egui::ComboBox::from_id_salt("project-agent-limit")
        .width(ui.available_width())
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut limit, None, "Existing limits");
            ui.selectable_value(&mut limit, Some(0), "Hold new launches");
            for n in [1, 2, 3, 4, 6, 8, 12, 16, 24, 32] {
                ui.selectable_value(
                    &mut limit,
                    Some(n),
                    if n == 1 {
                        "1 slot".to_owned()
                    } else {
                        format!("{n} slots")
                    },
                );
            }
        });
    if limit == Some(0) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "New tasks wait until you choose a slot limit or resume.",
        );
        if ui.button("Resume with existing limits").clicked() {
            limit = None;
        }
    }
    ui.weak("Direct subagents across this project’s threads while open. Running tasks finish. Other limits still apply.");
    if limit != state.limit {
        budget.set_limit(limit);
        ui.ctx().request_repaint();
    }
}
