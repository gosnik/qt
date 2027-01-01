//! Remote folder selection is separate from the project form. Only confirmation
//! changes the draft, and no selection writes project settings.
use super::*;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    pub(super) path: String,
    pub(super) error: Option<String>,
    focus_path: bool,
}

enum Choice {
    Browse(String),
    Confirm(String),
    Cancel,
}

impl Projects {
    pub(super) fn open_remote_picker(&mut self, path: String) {
        let Some(draft) = &self.draft else { return };
        if let Err(error) = draft.config(self.runtime.engine().cwd()) {
            self.notice = Some(error);
            return;
        }
        if self.runtime.engine().is_offline() {
            self.notice = Some("SSH projects require a network connection.".into());
            return;
        }
        self.notice = None;
        self.folders = None;
        self.remote_picker = Picker {
            open: true,
            path: if path.trim().is_empty() {
                "/".into()
            } else {
                path.clone()
            },
            error: None,
            focus_path: true,
        };
        self.browse_remote(self.remote_picker.path.clone());
    }

    fn browse_remote(&mut self, path: String) {
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let config = match draft.config(self.runtime.engine().cwd()) {
            Ok(config) => config,
            Err(error) => {
                self.remote_picker.error = Some(error);
                return;
            }
        };
        let connection = self.connection_for(config.clone());
        let sender = self.sender.clone();
        self.remote_picker.error = None;
        self.loading_folders = true;
        self.folder_generation = self.folder_generation.wrapping_add(1);
        let generation = self.folder_generation;
        drop(self.runtime.engine().spawn(async move {
            let result = connection
                .list_folders(&path)
                .await
                .map_err(|e| format!("{e:#}"));
            let _ = sender
                .send(Event::Folders {
                    generation,
                    config,
                    result,
                })
                .await;
        }));
    }

    fn close_remote_picker(&mut self) {
        self.remote_picker = Picker::default();
        self.folders = None;
        self.loading_folders = false;
        // A response from a cancelled browse must never update a later form.
        self.folder_generation = self.folder_generation.wrapping_add(1);
    }

    pub(super) fn remote_picker_ui(&mut self, ctx: &egui::Context) {
        if !self.remote_picker.open {
            return;
        }
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::new("remote-folder-picker")).show(ctx, |ui| {
            ui.set_min_width(420.);
            ui.heading("Browse remote folders");
            ui.weak("Choose a folder for the project form.");
            ui.separator();
            ui.horizontal(|ui| {
                let path = ui.add_enabled(
                    !self.loading_folders,
                    egui::TextEdit::singleline(&mut self.remote_picker.path)
                        .desired_width(325.)
                        .hint_text("Absolute remote folder"),
                );
                if self.remote_picker.focus_path && !self.loading_folders {
                    path.request_focus();
                    self.remote_picker.focus_path = false;
                }
                let enter = path.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui
                    .add_enabled(!self.loading_folders, egui::Button::new("Go"))
                    .clicked()
                    || enter
                {
                    choice = Some(Choice::Browse(self.remote_picker.path.clone()));
                }
            });
            if let Some(error) = &self.remote_picker.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if self.loading_folders {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Loading folders…");
                });
            }
            if let Some(folders) = &self.folders {
                let path = &folders.path;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.loading_folders && path != "/",
                            egui::Button::new("Up"),
                        )
                        .clicked()
                    {
                        let parent = path
                            .rsplit_once('/')
                            .map(|(p, _)| if p.is_empty() { "/" } else { p })
                            .unwrap_or("/")
                            .to_owned();
                        choice = Some(Choice::Browse(parent));
                    }
                    ui.weak(path);
                });
                egui::ScrollArea::vertical()
                    .id_salt(("remote-folders", path))
                    .max_height((ctx.content_rect().height() - 270.).clamp(100., 420.))
                    .show(ui, |ui| {
                        ui.set_min_width(400.);
                        for name in &folders.directories {
                            let response = ui.add_enabled(
                                !self.loading_folders,
                                egui::Button::new(name).frame(false),
                            );
                            if response.has_focus() {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                            if response.clicked() {
                                choice = Some(Choice::Browse(format!(
                                    "{}/{}",
                                    path.trim_end_matches('/'),
                                    name
                                )));
                            }
                        }
                        if folders.directories.is_empty() {
                            ui.weak("No subfolders");
                        }
                    });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    choice = Some(Choice::Cancel);
                }
                if ui
                    .add_enabled(
                        !self.loading_folders
                            && self.remote_picker.error.is_none()
                            && self
                                .folders
                                .as_ref()
                                .is_some_and(|folders| folders.path == self.remote_picker.path),
                        egui::Button::new(egui::RichText::new("Use this folder").strong()),
                    )
                    .clicked()
                {
                    choice = self
                        .folders
                        .as_ref()
                        .map(|folders| Choice::Confirm(folders.path.clone()));
                }
            });
        });
        if modal.should_close() {
            choice = Some(Choice::Cancel);
        }
        match choice {
            Some(Choice::Browse(path)) => self.browse_remote(path),
            Some(Choice::Confirm(path)) => {
                if let Some(draft) = &mut self.draft {
                    draft.folder = path;
                }
                self.close_remote_picker();
            }
            Some(Choice::Cancel) => self.close_remote_picker(),
            None => {}
        }
    }
}
