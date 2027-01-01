//! Isolated local state per campaign. A refresh never replaces an open form.
use super::*;
use qt_runtime::qt_extensions::workbench::instagram::Campaign;

struct Row {
    campaign: Campaign,
    panel: Panel,
    rebuild_preview: bool,
    status: Option<String>,
}

struct Change {
    campaigns: Vec<(Campaign, Option<String>)>,
    created: Option<String>,
}

#[derive(Default)]
pub(in crate::desktop::project) struct Queue {
    rows: Vec<Row>,
    selected: usize,
    picker: bool,
    pending: Option<crate::wake::Inbox<Result<Change>>>,
    error: String,
    name: String,
}

impl Queue {
    pub(in crate::desktop::project) fn restore(
        runtime: &Runtime,
        binding: Option<&Binding>,
    ) -> Self {
        let mut queue = Self::default();
        if let Some(binding) = binding {
            queue.request(runtime, binding, None);
        }
        queue
    }

    pub(in crate::desktop::project) fn activity(&self) -> impl Iterator<Item = String> + '_ {
        self.rows.iter().filter_map(|row| {
            let status = row.status.as_ref()?;
            Some(format!("Instagram · {} · {status}", row.campaign.name))
        })
    }

    fn request(&mut self, runtime: &Runtime, binding: &Binding, name: Option<String>) {
        let manager = Manager::new(runtime.agent_home());
        let root = runtime.engine().cwd().to_owned();
        let binding = binding.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx.into());
        self.error.clear();
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let created = name
                    .map(|name| binding.add_campaign(&manager, &root, &name))
                    .transpose()?
                    .map(|c| c.binding.campaign_key().to_owned());
                Ok(Change {
                    campaigns: binding
                        .campaigns(&manager, &root)?
                        .into_iter()
                        .map(|campaign| {
                            let status = publication_status(&campaign.binding, &manager, &root);
                            (campaign, status)
                        })
                        .collect(),
                    created,
                })
            })
            .await
            .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }

    pub(in crate::desktop::project) fn poll(&mut self, wake: &std::task::Waker) {
        let Some(rx) = &mut self.pending else { return };
        let result = match rx.poll(wake) {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Campaign worker stopped")),
        };
        self.pending = None;
        // A stale or unreadable slot must never retain an earlier success.
        for row in &mut self.rows {
            row.status = None;
        }
        match result {
            Ok(change) => {
                for (campaign, status) in change.campaigns {
                    let key = campaign.binding.campaign_key();
                    if let Some(row) = self
                        .rows
                        .iter_mut()
                        .find(|r| r.campaign.binding.campaign_key() == key)
                    {
                        row.status = status;
                        continue;
                    }
                    let created = change.created.as_deref() == Some(key);
                    self.rows.push(Row {
                        campaign,
                        status,
                        panel: Panel::default(),
                        rebuild_preview: false,
                    });
                    if created {
                        self.switch(self.rows.len() - 1);
                        self.name.clear();
                        self.picker = false;
                    }
                }
            }
            Err(error) => self.error = format!("{error:#}"),
        }
    }

    fn switch(&mut self, index: usize) {
        if index == self.selected {
            return;
        }
        let old = &mut self.rows[self.selected];
        old.rebuild_preview = old.panel.preview.take().is_some();
        self.selected = index;
    }

    pub(in crate::desktop::project) fn ui(
        &mut self,
        ui: &mut Ui,
        runtime: &Runtime,
        binding: &Binding,
        publisher: Option<&publisher::Binding>,
        chat: &qt_core::Conversation,
    ) {
        if self.rows.is_empty() {
            self.rows.push(Row {
                campaign: Campaign {
                    name: "Main carousel".into(),
                    binding: binding.clone(),
                },
                panel: Panel::default(),
                status: None,
                rebuild_preview: false,
            });
        }
        if self.picker {
            ui.heading("Campaigns");
            egui::ScrollArea::vertical()
                .id_salt("campaign picker")
                .show(ui, |ui| self.choices(ui, runtime, binding));
            return;
        }
        let row = &mut self.rows[self.selected];
        if row.rebuild_preview && row.panel.pending.is_none() {
            row.rebuild_preview = false;
            let draft = row.panel.draft.clone();
            row.panel
                .job(ui, runtime, &row.campaign.binding, move |b, m, r| {
                    Ok(Update::Preview(Preview::decode(b.preview(m, r, &draft)?)?))
                });
        }
        let mut open = false;
        let previous = row.panel.saved.version;
        let was_loaded = row.panel.loaded;
        ui.push_id(
            ("instagram campaign", row.campaign.binding.campaign_key()),
            |ui| {
                row.panel
                    .ui(ui, runtime, &row.campaign, publisher, chat, &mut open);
            },
        );
        if open && row.panel.pending.is_none() {
            self.picker = true;
        }
        // Discard and reload resets the panel even if the draft version is
        // unchanged. Refresh the separate job record too, including on revoke.
        if open
            || (was_loaded && !row.panel.loaded)
            || (row.status.is_some()
                && previous != row.panel.saved.version
                && row.panel.saved.version > 0)
        {
            self.request(runtime, binding, None);
        }
    }

    fn choices(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        if ui
            .add_enabled(
                self.pending.is_none(),
                egui::Button::new("Back to carousel"),
            )
            .clicked()
        {
            self.picker = false;
            return;
        }
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
        if self.pending.is_some() {
            ui.spinner();
        }
        let busy = self.pending.is_some() || self.rows[self.selected].panel.pending.is_some();
        let mut chosen = None;
        for (index, row) in self.rows.iter().enumerate() {
            if ui
                .add_enabled(!busy, egui::Button::new(&row.campaign.name))
                .clicked()
            {
                chosen = Some(index);
            }
            if let Some(status) = &row.status {
                ui.weak(format!("Saved activity · {status}"));
            }
        }
        if let Some(index) = chosen {
            self.switch(index);
            self.picker = false;
            ui.ctx().request_repaint();
            return;
        }
        ui.separator();
        let entry = ui.add_enabled(
            !busy,
            TextEdit::singleline(&mut self.name)
                .hint_text("Campaign name")
                .char_limit(64),
        );
        let enter = entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui
            .add_enabled(
                !busy && !self.name.trim().is_empty(),
                egui::Button::new("Create campaign"),
            )
            .clicked()
            || (enter && !busy && !self.name.trim().is_empty())
        {
            self.request(runtime, binding, Some(self.name.clone()));
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Refresh campaigns"))
            .clicked()
        {
            self.request(runtime, binding, None);
        }
    }
}

fn publication_status(binding: &Binding, manager: &Manager, root: &Path) -> Option<String> {
    let progress = match binding.publication_progress(manager, root) {
        Ok(progress) => progress?,
        Err(_) => return Some("Publication record unavailable".into()),
    };
    let revision = progress.revision.chars().take(12).collect::<String>();
    let mut label = format!("@{} · {} · {revision}", progress.username, progress.phase);
    if let Some(id) = progress.post_id {
        label.push_str(" · post ");
        label.push_str(&id);
    }
    if progress.superseded {
        label.push_str(" · earlier review");
    }
    Some(label)
}
