//! Per-project observations. A refresh never navigates or takes keyboard focus.
use crate::wake::Inbox;
use qt_runtime::Runtime;
use std::{
    path::Path,
    process::Command,
    task::Waker,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Indicators {
    branch: Option<String>,
    diagnostics: Vec<String>,
    unread: bool,
    known: Option<u64>,
    new_reviews: u64,
    pending: Option<Inbox<(Option<String>, Option<u64>)>>,
    due: Option<Instant>,
}

// Let Git resolve linked worktrees. Never read or display arbitrary bytes
// through a project's gitdir pointer.
fn branch(root: &Path) -> Option<String> {
    let mut command = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let out = command
        .current_dir(root)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()?;
    match out.status.code()? {
        0 => Some(String::from_utf8_lossy(&out.stdout).trim().to_string()),
        1 => Some("detached".into()),
        _ => None,
    }
}

impl Indicators {
    pub fn new(runtime: &Runtime) -> Self {
        let diagnostics = runtime.diagnostics();
        Self {
            unread: !diagnostics.is_empty(),
            diagnostics,
            ..Self::default()
        }
    }

    pub fn poll(&mut self, runtime: &Runtime, idle: bool, wake: &Waker) {
        let now = Instant::now();
        if self.pending.is_none() && self.due.is_none_or(|at| now >= at) {
            let root =
                (!runtime.engine().is_ssh_project()).then(|| runtime.engine().cwd().to_owned());
            let memory = runtime.memory().map(|m| m.runtime().clone());
            if root.is_none() && memory.is_none() {
                return;
            }
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx.into());
            self.due = Some(now + Duration::from_secs(5));
            runtime.engine().runtime_handle().spawn_blocking(move || {
                let current = root.as_deref().and_then(branch);
                let count = memory
                    .and_then(|m| m.reviews().review_statistics().ok())
                    .map(|s| s.pending.saturating_add(s.due_deferred));
                let _ = tx.try_send((current, count));
            });
        }
        if let Some(rx) = &mut self.pending {
            match rx.poll(wake) {
                Ok((branch, count)) => {
                    self.pending = None;
                    self.branch = branch;
                    if let Some(count) = count {
                        if let Some(old) = self.known {
                            if idle || count <= old {
                                self.new_reviews = self
                                    .new_reviews
                                    .saturating_add(count.saturating_sub(old))
                                    .min(count);
                                self.known = Some(count);
                            }
                        } else {
                            self.known = Some(count);
                        }
                    }
                }
                Err(async_channel::TryRecvError::Closed) => self.pending = None,
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
    }

    pub fn attention(&self) -> bool {
        self.unread || self.new_reviews > 0
    }
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) -> bool {
        if let Some(name) = &self.branch {
            ui.add(egui::Label::new(format!("Git · {name}")).truncate())
                .on_hover_text(name);
        }
        if !self.diagnostics.is_empty() {
            ui.menu_button(
                format!("Startup diagnostics ({})", self.diagnostics.len()),
                |ui| {
                    self.unread = false;
                    ui.set_max_width(360.);
                    egui::ScrollArea::vertical()
                        .max_height(300.)
                        .show(ui, |ui| {
                            for message in &self.diagnostics {
                                ui.add(egui::Label::new(message).wrap().halign(egui::Align::LEFT));
                            }
                        });
                },
            );
        }
        if self.new_reviews > 0
            && ui
                .button(format!("Memory · {} new or due", self.new_reviews))
                .clicked()
        {
            self.new_reviews = 0;
            ui.close();
            return true;
        }
        false
    }
}
