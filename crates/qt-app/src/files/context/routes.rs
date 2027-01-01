use super::*;

#[derive(Default)]
pub(super) struct Picker {
    scene: Option<String>,
    routes: Vec<String>,
    pending: Option<Receiver<Result<Vec<String>>>>,
    notice: String,
}

impl Picker {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        arrival: Option<&ActiveRoute>,
        options: &mut Options,
    ) {
        let scene = files.selected_scene().map(|s| s.id);
        if self.scene != scene {
            self.scene = scene.clone();
            self.routes.clear();
            self.notice.clear();
            self.pending = None;
            options.route = None;
            options.active = None;
            options.shared_with = None;
        }

        // Changing the scene drops its receiver, so an old worker cannot
        // overwrite a newer scene's choices.
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(_) => self.notice = "Route worker stopped. List routes again.".into(),
                Ok(Err(error)) => self.notice = error.to_string(),
                Ok(Ok(routes)) => {
                    if routes.is_empty() {
                        self.notice = "No route ends here. Save one in Reader preview.".into();
                    }
                    self.routes = routes;
                }
            }
            self.pending = None;
        }
        let Some(scene) = scene else {
            ui.weak("Select a linked scene to choose a saved route.");
            return;
        };

        let current = arrival.filter(|a| a.is_live() && a.current() == scene);
        if options.active.is_some() && current != options.active.as_ref() {
            options.active = None;
            options.shared_with = None;
        }
        if let Some(active) = current
            && ui
                .selectable_label(options.active.is_some(), "Current reader visit")
                .clicked()
        {
            options.active = options.active.is_none().then(|| active.clone());
            options.route = None;
            options.shared_with = None;
        }
        if ui.button("List routes").clicked() {
            self.routes.clear();
            self.notice.clear();
            let root = files.engine.cwd().to_owned();
            let check = crate::manuscript::authorize(
                &files.engine,
                &files.binding,
                ActionKind::StoryContext,
            );
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx);
            files.engine.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let lease = check().map_err(anyhow::Error::msg)?;
                    lease.require(ActionKind::Preview)?;
                    lease.require(ActionKind::Branches)?;
                    qt_novel::ReadingRoute::names_at(&root, &scene)
                })
                .await
                .map_err(|error| anyhow::anyhow!("route worker stopped: {error}"))
                .and_then(|result| result);
                let _ = tx.send(result).await;
            });
        }

        if self.pending.is_some() {
            ui.spinner();
        }
        if self.routes.is_empty() && options.route.is_none() && options.shared_with.is_none() {
            if !self.notice.is_empty() {
                ui.weak(&self.notice);
            }
            return;
        }
        if options.active.is_none() {
            let prior = options.route.clone();
            egui::ComboBox::from_id_salt("story-route-picker")
                .selected_text(options.route.as_deref().unwrap_or("Choose a route"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut options.route, None, "None");
                    for route in &self.routes {
                        ui.selectable_value(&mut options.route, Some(route.clone()), route);
                    }
                });
            if prior != options.route {
                options.shared_with = None;
            }
        }
        if options.shared_with.is_some()
            || (options.has_route()
                && self
                    .routes
                    .iter()
                    .any(|r| Some(r) != options.route.as_ref()))
        {
            ui.label("Evidence");
            egui::ComboBox::from_id_salt("story-shared-picker")
                .selected_text(options.shared_with.as_ref().map_or_else(
                    || "This path only".into(),
                    |name| format!("Shared with {name}"),
                ))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut options.shared_with, None, "This path only");
                    for route in &self.routes {
                        if Some(route) != options.route.as_ref() {
                            ui.selectable_value(
                                &mut options.shared_with,
                                Some(route.clone()),
                                format!("Shared with {route}"),
                            );
                        }
                    }
                });
        }
        if !self.notice.is_empty() {
            ui.weak(&self.notice);
        }
    }
}
