//! Thread organization uses the same project-store flags as the previous desktop.
use super::{Action, Page, Runtime};
use qt_core::projects::{ProjectStore, ThreadFlags};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

pub(super) type FlagReply = Result<BTreeMap<String, ThreadFlags>, String>;

#[derive(Default)]
pub(super) struct State {
    project: Option<String>,
    rename: Option<(String, String)>,
    flags: BTreeMap<String, ThreadFlags>,
    archived: bool,
    archiving_selected: Option<String>,
    show_all: bool,
    expanded: HashSet<(std::path::PathBuf, String)>,
    current_collapsed: HashSet<std::path::PathBuf>,
    expanded_groups: HashSet<std::path::PathBuf>,
    archived_groups: HashSet<std::path::PathBuf>,
    error: Option<String>,
    pending: Option<async_channel::Receiver<FlagReply>>,
}

pub(super) struct List<'a> {
    pub rows: &'a [(String, String)],
    pub groups: &'a [super::ThreadGroup],
    pub project_name: &'a str,
    pub selected: &'a str,
    pub root: &'a Path,
    pub runtime: &'a Runtime,
    pub action: &'a mut Option<Action>,
    pub running: &'a HashSet<String>,
    pub activity: &'a std::collections::HashMap<String, Activity>,
    pub unread: &'a HashSet<String>,
}

pub(in crate::desktop) struct Child {
    pub name: String,
    pub status: String,
    pub detail: String,
}

pub(in crate::desktop) struct Activity {
    pub needs_input: bool,
    pub status: Option<String>,
    pub since: Option<Instant>,
    pub children: Vec<Child>,
}

impl Activity {
    fn marker(&self) -> &'static str {
        if self.needs_input { "⚠" } else { "◌" }
    }
}

fn elapsed(since: Instant) -> String {
    let seconds = since.elapsed().as_secs();
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn activity_status(ui: &mut egui::Ui, activity: &Activity) {
    if let Some(status) = &activity.status {
        let label = activity.since.map_or_else(
            || status.clone(),
            |since| format!("{status} · {}", elapsed(since)),
        );
        ui.add(egui::Label::new(egui::RichText::new(label).weak()).truncate());
    }
}

impl State {
    pub(super) fn load(store: &ProjectStore, project: Option<&str>, ids: &[String]) -> Self {
        let result = project
            .map(|id| store.project_thread_flags(id, ids))
            .transpose();
        Self {
            project: project.map(str::to_owned),
            flags: result
                .as_ref()
                .ok()
                .and_then(|r| r.clone())
                .unwrap_or_default(),
            error: result.err().map(|e| format!("Thread settings: {e:#}")),
            ..Default::default()
        }
    }

    pub(super) fn flags_for(&self, id: &str) -> ThreadFlags {
        self.flags.get(id).copied().unwrap_or_default()
    }

    pub(super) fn refresh(&mut self, result: FlagReply) {
        match result {
            Ok(flags) => {
                self.flags = flags;
                self.error = None;
            }
            Err(error) => self.error = Some(format!("Thread settings: {error}")),
        }
    }

    /// Reconcile a completed write even if the Threads pane is hidden.
    /// A still-running write must finish before moving a thread.
    pub(super) fn flags_busy(&mut self) -> bool {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    self.refresh(result);
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.pending = None;
                    self.error = Some("Thread settings worker stopped.".into());
                }
                Err(async_channel::TryRecvError::Empty) => return true,
            }
        }
        false
    }

    fn change(
        &mut self,
        runtime: &Runtime,
        id: &str,
        change: impl FnOnce(&mut ThreadFlags) + Send + 'static,
    ) {
        if self.pending.is_some() {
            return;
        }
        let home = runtime.agent_home().clone();
        let Some(project) = self.project.clone() else {
            self.error = Some("Local project identity unavailable.".into());
            return;
        };
        let id = id.to_owned();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        runtime.engine().spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let store = ProjectStore::new(&home);
                store
                    .update_project_thread(&project, &id, change)
                    .map_err(|e| format!("{e:#}"))?;
                store
                    .project_thread_flags(&project, &[])
                    .map_err(|e| format!("{e:#}"))
            })
            .await
            .map_err(|e| format!("Thread settings worker stopped: {e}"))
            .and_then(|result| result);
            let _ = tx.send(result).await;
        });
    }

    fn poll(&mut self, ui: &egui::Ui) {
        if self.flags_busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, search: &mut String, mut list: List<'_>) {
        self.poll(ui);
        if self.pending.is_none()
            && let Some(id) = self.archiving_selected.take()
            && id == list.selected
            && self.error.is_none()
            && self.flags.get(&id).is_some_and(|flags| flags.archived)
        {
            *list.action = Some(Action::New);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("+  New thread").clicked() {
                *list.action = Some(Action::New);
            }
            if ui.button("+ New project").clicked() {
                *list.action = Some(Action::ConfigureProject(None));
            }
        });
        ui.add(egui::TextEdit::singleline(search).hint_text("Search threads…"));
        ui.separator();
        let rows = list.rows;
        let mut ordered: Vec<_> = rows.iter().collect();
        ordered.sort_by_key(|(id, _)| !self.flags.get(id).is_some_and(|f| f.pinned));
        let (archived, active): (Vec<_>, Vec<_>) = ordered.into_iter().partition(|(id, _)| {
            self.flags.get(id).is_some_and(|f| f.archived) && !list.running.contains(id)
        });
        if let Some(error) = &self.error {
            ui.label(error);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let current_active: Vec<_> = list
                .rows
                .iter()
                .filter_map(|(id, title)| list.activity.get(id).map(|a| (id, title, a)))
                .collect();
            let has_active = !current_active.is_empty()
                || list.groups.iter().any(|group| {
                    group
                        .rows
                        .iter()
                        .any(|row| group.activity.contains_key(&row.id))
                });
            let needs_input = current_active.iter().any(|(_, _, a)| a.needs_input);
            if has_active {
                ui.strong("Active");
                for (id, title, activity) in current_active {
                    if ui
                        .button(format!(
                            "{} {} · {}",
                            activity.marker(),
                            list.project_name,
                            title
                        ))
                        .clicked()
                    {
                        *list.action = Some(if id == list.selected {
                            Action::ShowChat
                        } else {
                            Action::Visit(Page::Thread(list.root.to_owned(), id.clone()))
                        });
                    }
                    activity_status(ui, activity);
                }
                for group in list.groups {
                    for row in &group.rows {
                        let (id, title) = (&row.id, &row.title);
                        if let Some(activity) = group.activity.get(id) {
                            if ui
                                .button(format!("{} {} · {}", activity.marker(), group.name, title))
                                .clicked()
                            {
                                *list.action = Some(Action::Visit(Page::Thread(
                                    group.root.clone(),
                                    id.clone(),
                                )));
                            }
                            activity_status(ui, activity);
                        }
                    }
                }
                ui.separator();
            }
            let current_open =
                !self.current_collapsed.contains(list.root) || !search.is_empty() || needs_input;
            ui.horizontal(|ui| {
                let toggle = ui.add_enabled(
                    !needs_input && search.is_empty(),
                    egui::Button::new(format!(
                        "{} {}",
                        if current_open { "▾" } else { "▸" },
                        list.project_name
                    ))
                    .frame(false),
                );
                if toggle.clicked() {
                    if current_open {
                        self.current_collapsed.insert(list.root.to_owned());
                    } else {
                        self.current_collapsed.remove(list.root);
                    }
                }
                if ui.small_button("Settings").clicked() {
                    *list.action = Some(Action::ConfigureProject(Some(list.root.to_path_buf())));
                }
            });
            if current_open {
                let count = active.len();
                let mut hidden = false;
                for (index, (id, title)) in active.into_iter().enumerate() {
                    if index >= 8
                        && !self.show_all
                        && search.is_empty()
                        && id != list.selected
                        && !list.running.contains(id)
                        && !list.unread.contains(id)
                        && !self.flags.get(id).is_some_and(|f| f.pinned)
                    {
                        hidden = true;
                        continue;
                    }
                    self.row(ui, id, title, &mut list);
                }
                if (hidden || (self.show_all && count > 8 && search.is_empty()))
                    && ui
                        .small_button(if self.show_all {
                            "Show less"
                        } else {
                            "Show all"
                        })
                        .clicked()
                {
                    self.show_all = !self.show_all;
                }
                if !archived.is_empty() {
                    if ui
                        .selectable_label(self.archived, format!("Archived ({})", archived.len()))
                        .clicked()
                    {
                        self.archived = !self.archived;
                    }
                    if self.archived
                        || !search.is_empty()
                        || archived.iter().any(|(id, _)| id == list.selected)
                    {
                        for (id, title) in archived {
                            self.row(ui, id, title, &mut list);
                        }
                    }
                }
            }
            for group in list.groups {
                let mut matches: Vec<_> = group.rows.iter().collect();
                matches.sort_by_key(|row| !row.pinned);
                if !search.is_empty() && matches.is_empty() {
                    continue;
                }
                let (archived, active): (Vec<_>, Vec<_>) = matches
                    .into_iter()
                    .partition(|row| row.archived && !group.running.contains(&row.id));
                let running = group.running.len();
                let label = if group.activity.values().any(|a| a.needs_input) {
                    format!("⚠ {} · needs input", group.name)
                } else if running == 0 {
                    group.name.clone()
                } else {
                    format!("{} · {running} running", group.name)
                };
                egui::CollapsingHeader::new(label)
                    .id_salt((&group.root, "threads"))
                    .open(
                        (!search.is_empty() || group.activity.values().any(|a| a.needs_input))
                            .then_some(true),
                    )
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let enabled = group.local && group.identity.is_some();
                            if ui
                                .add_enabled(enabled, egui::Button::new("+ New thread"))
                                .clicked()
                                && let Some(identity) = &group.identity
                            {
                                *list.action = Some(Action::NewInProject(
                                    group.root.clone(),
                                    identity.clone(),
                                ));
                            }
                            if ui
                                .add_enabled(
                                    enabled && group.can_remove,
                                    egui::Button::new("Remove project"),
                                )
                                .on_hover_text(if group.can_remove {
                                    "Remove from the project list; sessions stay on disk"
                                } else {
                                    "Finish active work and save project drafts first"
                                })
                                .clicked()
                                && let Some(identity) = &group.identity
                            {
                                *list.action = Some(Action::RemoveProject(
                                    group.root.clone(),
                                    identity.clone(),
                                ));
                            }
                        });
                        if ui.small_button("Project settings…").clicked() {
                            *list.action = Some(Action::ConfigureProject(Some(group.root.clone())));
                        }
                        let show_all = self.expanded_groups.contains(&group.root);
                        let count = active.len();
                        for (index, row) in active.into_iter().enumerate() {
                            let (id, title) = (&row.id, &row.title);
                            if index >= 8
                                && !show_all
                                && search.is_empty()
                                && !group.running.contains(id)
                                && !group.unread.contains(id)
                                && !row.pinned
                            {
                                continue;
                            }
                            let mark = if group.activity.get(id).is_some_and(|a| a.needs_input) {
                                "⚠ "
                            } else if group.running.contains(id) {
                                "◌ "
                            } else if group.unread.contains(id) {
                                "● "
                            } else {
                                ""
                            };
                            let pin = if row.pinned { "★ " } else { "" };
                            ui.horizontal(|ui| {
                                let key = (group.root.clone(), id.clone());
                                let children = group
                                    .activity
                                    .get(id)
                                    .map_or(&[][..], |a| a.children.as_slice());
                                if !children.is_empty() {
                                    let open = self.expanded.contains(&key);
                                    let toggle = ui
                                        .small_button(if open { "▾" } else { "▸" })
                                        .on_hover_text(format!("{} subagents", children.len()));
                                    toggle.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            true,
                                            format!(
                                                "{} subagents, {}",
                                                children.len(),
                                                if open { "expanded" } else { "collapsed" }
                                            ),
                                        )
                                    });
                                    if toggle.clicked() {
                                        if open {
                                            self.expanded.remove(&key);
                                        } else {
                                            self.expanded.insert(key.clone());
                                        }
                                    }
                                }
                                if ui
                                    .button(format!("{mark}{pin}{title}"))
                                    .on_hover_text(title)
                                    .clicked()
                                {
                                    *list.action = Some(Action::Visit(Page::Thread(
                                        group.root.clone(),
                                        id.clone(),
                                    )));
                                }
                            });
                            if let Some(activity) = group.activity.get(id) {
                                let open =
                                    self.expanded.contains(&(group.root.clone(), id.clone()));
                                if !open {
                                    activity_status(ui, activity);
                                } else {
                                    activity_status(ui, activity);
                                    child_rows(ui, &activity.children);
                                }
                            }
                        }
                        if count > 8
                            && search.is_empty()
                            && ui
                                .small_button(if show_all { "Show less" } else { "Show all" })
                                .clicked()
                        {
                            if show_all {
                                self.expanded_groups.remove(&group.root);
                            } else {
                                self.expanded_groups.insert(group.root.clone());
                            }
                        }
                        if !archived.is_empty() {
                            let open = self.archived_groups.contains(&group.root);
                            if ui
                                .selectable_label(open, format!("Archived ({})", archived.len()))
                                .clicked()
                            {
                                if open {
                                    self.archived_groups.remove(&group.root);
                                } else {
                                    self.archived_groups.insert(group.root.clone());
                                }
                            }
                            if open || !search.is_empty() {
                                for row in archived {
                                    if ui.button(&row.title).on_hover_text(&row.title).clicked() {
                                        *list.action = Some(Action::Visit(Page::Thread(
                                            group.root.clone(),
                                            row.id.clone(),
                                        )));
                                    }
                                }
                            }
                        }
                    });
            }
        });
    }

    fn row(&mut self, ui: &mut egui::Ui, id: &str, title: &str, list: &mut List<'_>) {
        let key = (list.root.to_owned(), id.to_owned());
        let flags = self.flags.get(id).copied().unwrap_or_default();
        let activity = list.activity.get(id);
        let children = activity.map_or(&[][..], |a| a.children.as_slice());
        ui.push_id(id, |ui| {
            ui.horizontal(|ui| {
                if !children.is_empty() {
                    let open = self.expanded.contains(&key);
                    let toggle = ui
                        .small_button(if open { "▾" } else { "▸" })
                        .on_hover_text(format!("{} subagents", children.len()));
                    toggle.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!(
                                "{} subagents, {}",
                                children.len(),
                                if open { "expanded" } else { "collapsed" }
                            ),
                        )
                    });
                    if toggle.clicked() {
                        if open {
                            self.expanded.remove(&key);
                        } else {
                            self.expanded.insert(key.clone());
                        }
                    }
                }
                let mut label = if flags.pinned {
                    format!("★ {title}")
                } else {
                    title.into()
                };
                if activity.is_some_and(|a| a.needs_input) {
                    label = format!("⚠ {label}");
                } else if list.unread.contains(id) {
                    label = format!("● {label}");
                }
                // Leave room for the actions menu even with a long title
                // and a disclosure button in a narrow Navigator.
                let available = (ui.available_width() - 40.).max(24.);
                let select = ui
                    .scope(|ui| {
                        ui.set_max_width(available);
                        ui.add(egui::Button::selectable(id == list.selected, &label).truncate())
                    })
                    .inner
                    .on_hover_text(title);
                if select.clicked() {
                    *list.action = Some(if id == list.selected {
                        Action::ShowChat
                    } else {
                        Action::Visit(Page::Thread(list.root.to_owned(), id.into()))
                    });
                }
                ui.menu_button("⋯", |ui| {
                    ui.add_enabled_ui(self.pending.is_none(), |ui| {
                        if ui.button("Rename").clicked() {
                            self.rename = Some((id.to_owned(), title.to_owned()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                !list.running.contains(id),
                                egui::Button::new(if flags.archived {
                                    "Unarchive"
                                } else {
                                    "Archive"
                                }),
                            )
                            .clicked()
                        {
                            if id == list.selected && !flags.archived {
                                self.archiving_selected = Some(id.to_owned());
                            }
                            self.change(list.runtime, id, |f| {
                                f.archived = !f.archived;
                                if f.archived {
                                    f.pinned = false;
                                }
                            });
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                !list.running.contains(id) && id != list.selected,
                                egui::Button::new("Move to project…"),
                            )
                            .clicked()
                        {
                            *list.action =
                                Some(Action::MoveThread(list.root.to_owned(), id.to_owned()));
                            ui.close();
                        }
                        if !flags.archived
                            && ui
                                .button(if flags.pinned { "Unpin" } else { "Pin" })
                                .clicked()
                        {
                            self.change(list.runtime, id, |f| f.pinned = !f.pinned);
                            ui.close();
                        }
                    });
                });
            });
            if let Some(activity) = activity {
                if let Some(status) = &activity.status {
                    let status = if !children.is_empty()
                        && !self.expanded.contains(&key)
                        && activity.since.is_some()
                    {
                        let count = children.len();
                        let suffix = if count == 1 { "" } else { "s" };
                        if status == "Running subagent" {
                            format!("{count} subagent{suffix} running")
                        } else {
                            format!("{count} subagent{suffix} · {status}")
                        }
                    } else {
                        status.clone()
                    };
                    let status = activity.since.map_or_else(
                        || status.clone(),
                        |since| format!("{status} · {}", elapsed(since)),
                    );
                    ui.add(egui::Label::new(egui::RichText::new(status).weak()).truncate());
                }
                if self.expanded.contains(&key) {
                    child_rows(ui, children);
                }
            }
        });
        if let Some((id, name)) = &mut self.rename {
            let mut done = false;
            egui::Modal::new("rename-thread".into()).show(ui.ctx(), |ui| {
                ui.heading("Rename thread");
                ui.text_edit_singleline(name);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        *list.action = Some(Action::RenameThread(
                            list.root.to_owned(),
                            id.clone(),
                            name.clone(),
                        ));
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if done {
                self.rename = None;
            }
        }
    }
}

fn child_rows(ui: &mut egui::Ui, children: &[Child]) {
    for (index, child) in children.iter().enumerate() {
        ui.horizontal(|ui| {
            let mark = match child.status.as_str() {
                "completed" => "✓",
                "failed" | "interrupted" => "!",
                "running" => "◌",
                _ => "·",
            };
            ui.weak(format!("  {mark} {} · {}", child.name, child.status))
                .on_hover_text(&child.detail);
        });
        if !child.detail.is_empty() {
            ui.indent(("detail", index), |ui| {
                ui.weak(&child.detail);
            });
        }
    }
}
