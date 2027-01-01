//! Each episode owns its editor state and pending workers. Only the active
//! one draws, while Activity keeps the receipts of every open project.
use super::*;
use qt_runtime::qt_extensions::workbench::publisher::Episode;

struct Row {
    episode: Episode,
    panel: Panel,
}

struct Change {
    rows: Vec<Row>,
    created: Option<String>,
}

#[derive(Default)]
pub(in crate::desktop) struct Queue {
    rows: Vec<Row>,
    selected: usize,
    pending: Option<crate::wake::Inbox<anyhow::Result<Change>>>,
    error: Option<String>,
    name: String,
    adding: bool,
}

impl Queue {
    pub(in crate::desktop) fn restore(runtime: &Runtime, binding: Option<&Binding>) -> Self {
        let mut queue = Self::default();
        if let Some(binding) = binding {
            queue.request(runtime, binding, None);
        }
        queue
    }

    fn request(&mut self, runtime: &Runtime, binding: &Binding, name: Option<String>) {
        let manager = Manager::new(runtime.agent_home());
        let root = runtime.engine().cwd().to_owned();
        let binding = binding.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx.into());
        self.error = None;
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let created = if let Some(name) = name {
                    Some(
                        binding
                            .add_episode(&manager, &root, &name)?
                            .binding
                            .queue_id()
                            .to_owned(),
                    )
                } else {
                    None
                };
                let mut rows = Vec::new();
                for episode in binding.episodes(&manager, &root)? {
                    let mut panel = Panel::default();
                    match episode.binding.upload_progress(&manager, &root) {
                        Ok(progress) => panel.set_progress(progress),
                        Err(_) => panel.receipt_error = true,
                    }
                    rows.push(Row { episode, panel });
                }
                Ok(Change { rows, created })
            })
            .await
            .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }

    pub(in crate::desktop) fn poll(&mut self, wake: &std::task::Waker) {
        let Some(rx) = &mut self.pending else { return };
        let result = match rx.poll(wake) {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Episode worker stopped")),
        };
        self.pending = None;
        match result {
            Ok(Change { rows, created }) => {
                // The index only appends. Keep existing workers, unsaved forms,
                // connections and editor state even after additions elsewhere.
                for row in rows {
                    let id = row.episode.binding.queue_id();
                    if let Some(existing) = self
                        .rows
                        .iter_mut()
                        .find(|r| r.episode.binding.queue_id() == id)
                    {
                        if !existing.panel.loaded {
                            existing.panel = row.panel;
                        }
                        continue;
                    }
                    if created.as_deref() == Some(id) {
                        self.selected = self.rows.len();
                        self.name.clear();
                        self.adding = false;
                    }
                    self.rows.push(row);
                }
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    pub(in crate::desktop) fn activity(&self) -> impl Iterator<Item = String> + '_ {
        self.rows.iter().filter_map(|r| {
            r.panel
                .activity()
                .map(|status| format!("{} · {status}", r.episode.name))
        })
    }

    pub(in crate::desktop) fn ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        files: &mut crate::files::Files,
        chat: &qt_core::Conversation,
    ) {
        if let Some(error) = &self.error {
            ui.label(error);
        }
        if self.rows.is_empty() {
            if self.pending.is_some() {
                ui.spinner();
            } else if ui.button("Retry loading episodes").clicked() {
                self.request(runtime, binding, None);
                ui.ctx().request_repaint();
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("episode queue")
                .width((ui.available_width() - 104.).clamp(100., 340.))
                .truncate()
                .selected_text(&self.rows[self.selected].episode.name)
                .show_ui(ui, |ui| {
                    for (i, row) in self.rows.iter().enumerate() {
                        let panel = &row.panel;
                        let status = if let Some(rx) = &panel.pending {
                            if rx.is_empty() && !rx.is_closed() {
                                " · Working"
                            } else {
                                " · Result ready"
                            }
                            .into()
                        } else if let Some(progress) = panel.snapshot() {
                            format!(" · {}", phase_label(&progress.phase))
                        } else if panel.receipt_error || panel.check_failed {
                            " · Check required".into()
                        } else if panel.draft.reviewed().is_some() {
                            " · Saved review".into()
                        } else if panel.prepared.is_some() {
                            " · Draft".into()
                        } else {
                            String::new()
                        };
                        ui.selectable_value(
                            &mut self.selected,
                            i,
                            format!("{}{status}", row.episode.name),
                        );
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            self.pending.is_none(),
                            egui::Button::new("Refresh episode list"),
                        )
                        .clicked()
                    {
                        self.request(runtime, binding, None);
                        ui.close();
                        ui.ctx().request_repaint();
                    }
                });
            if self.pending.is_some() {
                ui.spinner();
            } else if ui
                .small_button(if self.adding { "Cancel" } else { "+ Episode" })
                .clicked()
            {
                self.adding = !self.adding;
                self.error = None;
            }
        });
        if self.adding && self.pending.is_none() {
            ui.horizontal_wrapped(|ui| {
                let entry = ui.add(
                    TextEdit::singleline(&mut self.name)
                        .hint_text("Episode name")
                        .char_limit(64)
                        .desired_width(180.),
                );
                let submit = entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Create").clicked() || submit) && !self.name.trim().is_empty() {
                    self.request(runtime, binding, Some(self.name.clone()));
                    ui.ctx().request_repaint();
                }
            });
        }
        let row = &mut self.rows[self.selected];
        ui.push_id(
            ("publisher episode", row.episode.binding.queue_id()),
            |ui| row.panel.ui(ui, runtime, &row.episode.binding, files, chat),
        );
        if let Some((source, beat, version)) = row.panel.plan.open_source.take() {
            let binding = row.episode.binding.clone();
            let manager = Manager::new(runtime.agent_home());
            files.open_bound_source(source.clone().into(), move |root| {
                let (path, revision, lease) =
                    binding
                        .beat_source(&manager, root, version, &beat)
                        .map_err(|error| format!("Cannot open script source · {error:#}"))?;
                if path != source {
                    return Err("Script source changed. Reload the episode.".into());
                }
                Ok((revision, Arc::new(lease)))
            });
        }
    }
}
