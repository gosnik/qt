//! Thread file operations keep conversations and authority in their original scope.
use super::*;
use qt_core::message::ContentBlock;
use std::collections::HashMap;

type Flags = Result<std::collections::BTreeMap<String, qt_core::projects::ThreadFlags>, String>;

#[derive(Default)]
pub(super) struct Operations {
    choosing: Option<(PathBuf, String)>,
    pending: Option<crate::wake::Inbox<anyhow::Result<Done>>>,
    drafts: HashMap<(PathBuf, String), (String, Vec<ContentBlock>)>,
}

enum Done {
    Renamed(PathBuf, String, String),
    Moved {
        from: PathBuf,
        to: PathBuf,
        id: String,
        source_rows: Vec<SessionSummary>,
        target_rows: Vec<SessionSummary>,
        source_flags: Flags,
        target_flags: Flags,
        flag_warning: Option<String>,
    },
}

impl Operations {
    pub(super) fn prevents_project_removal(&self, root: &std::path::Path) -> bool {
        self.pending.is_some()
            || self.choosing.as_ref().is_some_and(|(path, _)| path == root)
            || self.drafts.keys().any(|(path, _)| path == root)
    }
}

impl Desktop {
    pub(super) fn thread_action(&mut self, action: &Action) -> bool {
        match action {
            Action::MoveThread(root, id) => {
                self.thread_ops.choosing = Some((root.clone(), id.clone()));
                true
            }
            Action::RenameThread(root, id, name) => {
                let (root, id, name) = (root.clone(), id.clone(), name.clone());
                self.start_thread_change(root, id, None, Some(name));
                true
            }
            _ => false,
        }
    }

    fn start_thread_change(
        &mut self,
        root: PathBuf,
        id: String,
        to: Option<PathBuf>,
        name: Option<String>,
    ) {
        if self.thread_ops.pending.is_some() {
            return;
        }
        if to.is_some()
            && self
                .work
                .iter_mut()
                .any(|w| (w.root == root || to.as_ref() == Some(&w.root)) && w.flags_busy())
        {
            self.work[self.current].notice =
                Some("Wait for thread settings to finish updating before moving.".into());
            return;
        }
        let Some(w) = self.work.iter().find(|w| w.root == root) else {
            return;
        };
        let Some(row) = w.saved.iter().find(|r| r.id == id) else {
            return;
        };
        let path = row.path.clone();
        let cached = w.threads.iter().enumerate().find(|(_, t)| t.id == id);
        if w.runtime.subagents().session_has_active_workers(&id) {
            self.work[self.current].notice =
                Some("Wait for this thread’s subagents to finish before changing it.".into());
            return;
        }
        if cached.is_some_and(|(i, t)| {
            t.chat.busy()
                || !t.chat.transferable_draft()
                || !t.can_transfer()
                || (to.is_some() && i == w.selected)
        }) {
            self.work[self.current].notice = Some(
                "Stop and close the active thread or finish its review before changing it.".into(),
            );
            return;
        }
        if let Some(target) = &to
            && (target == &root
                || !self
                    .projects
                    .rows
                    .iter()
                    .any(|p| p.path == *target && p.ssh.is_none()))
        {
            self.work[self.current].notice = Some("Choose a registered local project.".into());
            return;
        }
        let conversation = cached.map(|(_, t)| t.chat.shared_conversation());
        let home = w.runtime.agent_home().clone();
        let source_identity = w.identity.clone();
        let dir = w.runtime.options().session_dir.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.thread_ops.pending = Some(rx.into());
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<Done> {
                if let Some(to) = to {
                    let store = ProjectStore::new(&home);
                    let source_id = store.identity(&root)?;
                    anyhow::ensure!(
                        source_identity.as_ref() == Some(&source_id),
                        "Source project changed"
                    );
                    let target_id = store.identity(&to)?;
                    anyhow::ensure!(
                        store.project(&to).is_some_and(|p| p.ssh.is_none()),
                        "Destination project changed"
                    );
                    anyhow::ensure!(
                        !qt_core::projects::project_sessions(&home, &to, dir.as_deref())
                            .iter()
                            .any(|row| row.id == id),
                        "Destination already contains a thread with this ID"
                    );
                    qt_core::projects::move_session(&home, &path, &to, dir.as_deref())?;
                    let flag_warning = store
                        .move_project_thread_flags(&source_id, &target_id, &id)
                        .err()
                        .map(|e| {
                            format!("Thread moved, but flags could not be transferred: {e:#}")
                        });
                    let source_rows =
                        qt_core::projects::project_sessions(&home, &root, dir.as_deref());
                    let target_rows =
                        qt_core::projects::project_sessions(&home, &to, dir.as_deref());
                    // Load flags off the UI thread, including migration of any
                    // legacy per-thread flags for the refreshed session lists.
                    let flags = |project: &str, rows: &[SessionSummary]| {
                        let ids = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
                        store
                            .project_thread_flags(project, &ids)
                            .map_err(|e| format!("{e:#}"))
                    };
                    let source_flags = flags(&source_id, &source_rows);
                    let target_flags = flags(&target_id, &target_rows);
                    Ok(Done::Moved {
                        from: root,
                        to,
                        id,
                        source_rows,
                        target_rows,
                        source_flags,
                        target_flags,
                        flag_warning,
                    })
                } else {
                    let name = name.unwrap_or_default();
                    if let Some(c) = conversation {
                        c.set_name(&name)?;
                    } else {
                        qt_core::projects::rename_session_file(&path, &name)?;
                    }
                    Ok(Done::Renamed(root, id, name))
                }
            })();
            let _ = tx.send_blocking(result);
        });
    }

    pub(super) fn thread_operations_ui(
        &mut self,
        ctx: &egui::Context,
        wake: &std::task::Waker,
    ) -> bool {
        if let Some(rx) = &mut self.thread_ops.pending {
            let result = match rx.poll(wake) {
                Ok(r) => Some(r),
                Err(async_channel::TryRecvError::Empty) => None,
                Err(_) => Some(Err(anyhow::anyhow!("Thread worker stopped"))),
            };
            if let Some(result) = result {
                self.thread_ops.pending = None;
                match result {
                    Ok(Done::Renamed(root, id, name)) => {
                        if let Some(w) = self.work.iter_mut().find(|w| w.root == root) {
                            for t in &mut w.threads {
                                if t.id == id {
                                    t.name = if name.trim().is_empty() {
                                        "New thread".into()
                                    } else {
                                        name.trim().into()
                                    };
                                }
                            }
                            for row in &mut w.saved {
                                if row.id == id {
                                    row.name =
                                        Some(name.trim().into()).filter(|n: &String| !n.is_empty());
                                    row.title = row
                                        .name
                                        .clone()
                                        .unwrap_or_else(|| row.first_message.clone());
                                }
                            }
                        }
                    }
                    Ok(Done::Moved {
                        from,
                        to,
                        id,
                        source_rows,
                        target_rows,
                        source_flags,
                        target_flags,
                        flag_warning,
                    }) => {
                        self.activity.moved_thread(&from, &to, &id);
                        if let Some(draft) =
                            self.thread_ops.drafts.remove(&(from.clone(), id.clone()))
                        {
                            self.thread_ops
                                .drafts
                                .insert((to.clone(), id.clone()), draft);
                        }
                        if let Some(w) = self.work.iter_mut().find(|w| w.root == from) {
                            if let Some(index) = w.threads.iter().position(|t| t.id == id) {
                                let draft = w.threads[index].chat.take_plain_draft();
                                w.threads.remove(index);
                                if w.selected > index {
                                    w.selected -= 1;
                                }
                                self.thread_ops
                                    .drafts
                                    .insert((to.clone(), id.clone()), draft);
                            }
                            w.replace_saved(source_rows, source_flags);
                        }
                        if let Some(w) = self.work.iter_mut().find(|w| w.root == to) {
                            w.replace_saved(target_rows, target_flags);
                        }
                        self.work[self.current].notice = flag_warning;
                        self.navigate(Action::Visit(Page::Thread(to, id)));
                        ctx.request_repaint();
                    }
                    Err(error) => {
                        self.work[self.current].notice =
                            Some(format!("Thread change failed: {error:#}"))
                    }
                }
            } else {
                egui::Modal::new("thread-operation".into()).show(ctx, |ui| {
                    ui.spinner();
                    ui.label("Updating thread…");
                });
                return true;
            }
        }
        if let Some((root, id)) = self.thread_ops.choosing.clone() {
            let mut chosen = None;
            let mut cancel = false;
            egui::Modal::new("move-thread".into()).show(ctx, |ui| {
                ui.heading("Move thread to project");
                ui.label("The thread will move to the selected project. Unsent text and attachments stay in this window until you close it.");
                for p in &self.projects.rows {
                    if p.path != root && p.ssh.is_none() && ui.button(&p.name).clicked() { chosen = Some(p.path.clone()); }
                }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
            if cancel || chosen.is_some() {
                self.thread_ops.choosing = None;
            }
            if let Some(to) = chosen {
                self.start_thread_change(root, id, Some(to), None);
            }
            return true;
        }
        false
    }

    pub(super) fn restore_thread_draft(&mut self, workspace: usize) {
        let w = &mut self.work[workspace];
        let t = &mut w.threads[w.selected];
        if let Some((text, images)) = self
            .thread_ops
            .drafts
            .remove(&(w.root.clone(), t.id.clone()))
        {
            t.chat.restore_prompt(text, images);
        }
    }
}
