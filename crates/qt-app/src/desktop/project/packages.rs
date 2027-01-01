use super::*;
use qt_runtime::qt_extensions::workbench::{
    Pin,
    inspection::{Inspection, PackageStatus},
    pack::NOVELIST_VERSION,
    providers::Choice,
    script::SDK,
};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    Loading(Receiver<anyhow::Result<Inspection>>),
    Ready(anyhow::Result<Inspection>),
}

#[derive(Default)]
pub(super) enum Candidate {
    #[default]
    Idle,
    Reviewing(Receiver<anyhow::Result<serde_json::Value>>),
    Ready(anyhow::Result<serde_json::Value>),
}

impl Candidate {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        runtime: &Runtime,
        project: &std::path::Path,
    ) -> Option<(String, String, std::collections::BTreeSet<String>)> {
        if let Self::Reviewing(rx) = self {
            match rx.try_recv() {
                Ok(result) => *self = Self::Ready(result),
                Err(async_channel::TryRecvError::Closed) => {
                    *self = Self::Ready(Err(anyhow::anyhow!("Review stopped")))
                }
                Err(_) => {
                    ui.spinner();
                    return None;
                }
            }
        }
        match self {
            Self::Ready(Ok(review)) => {
                ui.strong(format!("Novelist {}", review["version"].as_str()?));
                ui.weak("Adds manuscript tools, story relationships and layouts. Linking a scene is a separate action.");
                ui.label(format!("Requested grants · {}", review["requested"]));
                ui.label(format!(
                    "Added · {}    Removed · {}",
                    review["added"], review["removed"]
                ));
                ui.collapsing("Inspect scripts and digest", |ui| {
                    ui.monospace(review["digest"].as_str().unwrap_or_default());
                    if let Some(scripts) = review["scripts"].as_object() {
                        for (file, lines) in scripts {
                            ui.strong(file);
                            if let Some(lines) = lines.as_array() {
                                for line in lines {
                                    ui.monospace(line.as_str().unwrap_or_default());
                                }
                            }
                        }
                    }
                });
                ui.weak("Enables this exact version for the installation and activates it in this project. Other projects already pinned to it can load it again.");
                if ui.button("Activate Novelist for this project").clicked() {
                    return Some((
                        review["digest"].as_str()?.into(),
                        review["review_key"].as_str()?.into(),
                        serde_json::from_value(review["requested"].clone()).ok()?,
                    ));
                }
            }
            Self::Ready(Err(e)) => {
                ui.label(format!("Novelist review failed · {e:#}"));
            }
            _ => {}
        }
        if ui
            .button("Review bundled Novelist…")
            .on_hover_text(
                "Install the bundled archive for inspection without enabling its scripts.",
            )
            .clicked()
        {
            let manager = Manager::new(runtime.agent_home());
            let path = project.to_owned();
            let (tx, rx) = async_channel::bounded(1);
            *self = Self::Reviewing(rx);
            runtime.engine().spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    use qt_runtime::qt_extensions::workbench::{digest, pack};
                    let bytes = pack::novelist()?;
                    let hash = manager.install_pinned(&bytes, &digest(&bytes))?;
                    manager.review_candidate(&path, &hash)
                })
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
                let _ = tx.send(result).await;
            });
        }
        None
    }
}

impl Workspace {
    fn inspect(&mut self) {
        if self.runtime.engine().is_ssh_project() {
            return;
        }
        match &self.inspection {
            State::Idle => {
                let (tx, rx) = async_channel::bounded(1);
                self.inspection = State::Loading(rx);
                let manager = Manager::new(self.runtime.agent_home());
                let path = self.root.clone();
                self.runtime.engine().spawn(async move {
                    let result =
                        tokio::task::spawn_blocking(move || manager.inspect_project(&path))
                            .await
                            .map_err(anyhow::Error::from)
                            .and_then(|r| r);
                    let _ = tx.send(result).await;
                });
            }
            State::Loading(rx) => match rx.try_recv() {
                Ok(result) => self.inspection = State::Ready(result),
                Err(async_channel::TryRecvError::Closed) => {
                    self.inspection =
                        State::Ready(Err(anyhow::anyhow!("Inspection worker stopped")))
                }
                Err(_) => {}
            },
            State::Ready(_) => {}
        }
    }

    pub fn packages(&mut self, ctx: &egui::Context) {
        if !self.manage {
            return;
        }
        self.inspect();
        let mut open = true;
        let mut refresh = false;
        let mut rollback = None;
        let mut activate = None;
        let active = &self.workbench;
        let prose = self.activities.is_novel();
        egui::Window::new(if prose{"Writing tools"}else{"Workspace packages"})
            .open(&mut open)
            .default_width(558.)
            .default_pos(ctx.viewport_rect().center()-egui::vec2(279.,232.))
            .show(ctx, |ui| {
                ui.heading(&self.name);
                if self.runtime.engine().is_ssh_project() {
                    ui.label("Workspace packages are available in local projects.");
                    return;
                }
                if !prose {ui.weak(format!(
                    "SDK {SDK}   ·   Loaded generation {}   ·   {} active",
                    active.generation, active.pins.len()
                ));}
                if let Some(error) = &self.package_error {
                    ui.colored_label(ui.visuals().error_fg_color,error);
                }
                if active.safe_mode {
                    ui.label("Safe mode · Package code is disabled.");
                }
                ui.add_space(6.);
                egui::ScrollArea::vertical().max_height(460.).show(ui, |ui| {
                    if !active.safe_mode && self.reload.is_none() {
                        if !active.pins.iter().any(|p|p.id=="example.novelist.workbench" && p.version == NOVELIST_VERSION && p.grants.contains("manuscript.ui")){
                            activate=self.candidate.show(ui,&self.runtime,&self.root);
                        }else{ui.label("Writing tools active");}
                        ui.separator();
                    }
                    if prose {ui.collapsing("Package details",|ui|self.inspection.show(ui,active));}else{self.inspection.show(ui, active);}
                    if let Some(previous) = &active.previous {
                        ui.separator();
                        ui.push_id(active.generation, |ui| {
                            ui.collapsing("Review previous activation", |ui| {
                                if previous.is_empty() {
                                    ui.label("This will deactivate all project packages.");
                                }
                                for pin in previous {
                                    package_details(ui,pin);
                                }
                                let trusted_native = previous.iter().any(|pin| {
                                    pin.provider.as_ref().is_some_and(|p| p.backend == Choice::TrustedNative)
                                });
                                if trusted_native {
                                    ui.label("Select the native provider again with explicit trust in qt-cli.");
                                } else if ui.add_enabled(self.reload.is_none(), egui::Button::new("Restore these packages and grants")).clicked() {
                                    rollback = Some(active.generation);
                                }
                            });
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if self.reload.is_some() {
                        ui.spinner();
                    } else {
                        if ui.add_enabled(!matches!(self.inspection, State::Loading(_)), egui::Button::new("Refresh status")).clicked() {
                            self.inspection = State::Idle;
                        }
                        refresh = ui.button(if prose {"Refresh writing tools"}else{"Reload project packages"}).clicked();
                    }
                });
            });
        if !open {
            self.candidate = Default::default();
            self.inspection = State::Idle;
        }
        if refresh || rollback.is_some() || activate.is_some() {
            let (tx, rx) = async_channel::bounded(1);
            self.reload = Some(rx.into());
            let manager = Manager::new(self.runtime.agent_home());
            let project = self.root.clone();
            let engine = self.runtime.engine();
            engine.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    if let Some((hash, key, grants)) = activate {
                        manager.enable(&hash, true)?;
                        manager.activate_reviewed(&project, &hash, grants, None, Some(&key))
                    } else if rollback.is_some() {
                        manager.rollback_generation(&project, rollback)
                    } else {
                        manager.load(&project)
                    }
                })
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
                let _ = tx.send(result).await;
            });
        }
        self.manage = open;
    }
}

impl State {
    fn show(&self, ui: &mut egui::Ui, active: &Workbench) {
        match self {
            State::Ready(Ok(report)) => {
                if report.generation != active.generation {
                    ui.label(format!(
                        "Saved generation {} differs from this window.",
                        report.generation
                    ));
                }
                if report.packages.is_empty() {
                    ui.weak("No packages selected. Use qt-cli workbench to inspect and install a package.");
                }
                for warning in &report.warnings {
                    ui.colored_label(ui.visuals().warn_fg_color, warning);
                }
                for row in &report.packages {
                    ui.push_id(&row.pin.digest, |ui| {
                        let reason = active
                            .unavailable
                            .get(&row.pin.id)
                            .filter(|_| report.generation == active.generation)
                            .map(String::as_str);
                        details(ui, row, active.pins.contains(&row.pin), reason)
                    });
                }
            }
            State::Ready(Err(e)) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Cannot inspect selection · {e:#}"),
                );
            }
            _ => {
                ui.spinner();
                return;
            }
        }
        for pin in &active.pins {
            if let State::Ready(Ok(report)) = self
                && report.packages.iter().any(|row| row.pin == *pin)
            {
                continue;
            }
            ui.label("Loaded in this window");
            package_details(ui, pin);
        }
    }
}

fn package_details(ui: &mut egui::Ui, pin: &Pin) {
    ui.separator();
    ui.strong(format!("{}   {}", pin.id, pin.version));
    ui.weak("Package SHA-256");
    ui.monospace(&pin.digest);
    ui.label(format!(
        "Granted   {}",
        pin.grants.iter().cloned().collect::<Vec<_>>().join(", ")
    ));
    if let Some(binding) = &pin.provider {
        ui.label(format!("{:?}   ·   {}", binding.backend, binding.target));
        ui.monospace(&binding.sha256);
        ui.weak("Provider runs in a separate CLI invocation. No desktop restart required.");
    }
}

fn details(ui: &mut egui::Ui, row: &PackageStatus, loaded: bool, reason: Option<&str>) {
    egui::Frame::group(ui.style())
        .corner_radius(9.)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 4.).max(200.));
            let state = if !row.enabled {
                "Disabled"
            } else if row.metadata.is_err() {
                "Unavailable"
            } else if loaded {
                "Loaded"
            } else if reason.is_some() {
                "Blocked"
            } else {
                "Selected on disk"
            };
            ui.horizontal_wrapped(|ui| {
                let name = row
                    .metadata
                    .as_ref()
                    .map_or(row.pin.id.as_str(), |m| m.name.as_str());
                ui.label(RichText::new(name).strong().size(16.));
                ui.weak(&row.pin.version);
                let color = if !row.enabled || row.metadata.is_err() || reason.is_some() {
                    ui.visuals().warn_fg_color
                } else {
                    ui.visuals().hyperlink_color
                };
                egui::Frame::new()
                    .corner_radius(7.)
                    .fill(color.gamma_multiply(0.12))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.colored_label(color, state);
                    });
            });
            if row.enabled
                && row.metadata.is_ok()
                && let Some(reason) = reason
            {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
            if !row.enabled && loaded {
                ui.label("Reload to remove this view from the window.");
            }
            if let Some(provider) = &row.pin.provider {
                ui.label(format!("{:?}   ·   {}", provider.backend, provider.target));
                ui.weak("Provider changes take effect on the next CLI launch.");
                if row.unresolved {
                    ui.label("Provider running or awaiting recovery. Check qt-cli workbench jobs.");
                }
                for id in &row.interrupted {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Quarantined · Inspect request {id}"),
                    );
                }
            }
            ui.label(format!(
                "Project grants   {}",
                row.pin
                    .grants
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            if let Ok(meta) = &row.metadata {
                if meta.requested != row.pin.grants {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!(
                            "Requested permissions differ · {}",
                            meta.requested
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                } else {
                    ui.weak("Requested permissions match these grants.");
                }
            } else if let Err(error) = &row.metadata {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.collapsing("Provenance and projects", |ui| {
                if let Ok(meta) = &row.metadata {
                    ui.label(format!(
                        "Declared publisher   {}",
                        meta.publisher.as_deref().unwrap_or("Unspecified")
                    ));
                }
                ui.monospace(&row.pin.id);
                ui.weak("Pinned package SHA-256");
                ui.add(
                    egui::Label::new(RichText::new(&row.pin.digest).monospace())
                        .wrap()
                        .selectable(true),
                );
                if let Some(binding) = &row.pin.provider {
                    ui.weak("Provider SHA-256");
                    ui.monospace(&binding.sha256);
                }
                ui.weak("Projects selecting this digest");
                for project in &row.projects {
                    ui.label(project.display().to_string());
                }
            });
            if let Ok(meta) = &row.metadata {
                for (path, source) in &meta.scripts {
                    ui.collapsing(format!("Inspect {path}"), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(path)
                            .max_height(210.)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(source).monospace())
                                        .wrap()
                                        .selectable(true),
                                );
                            });
                    });
                }
            }
        });
    ui.add_space(6.);
}
