//! Transient status for this conversation's shell and provider retries.
use qt_core::message::BashExecutionMessage;
use std::time::{Duration, Instant};

struct Retry {
    attempt: u32,
    max_attempts: u32,
    until: Instant,
    error: String,
}

struct Shell {
    command: String,
    output: crate::wake::Inbox<String>,
    result: crate::wake::Inbox<Result<BashExecutionMessage, String>>,
    tail: String,
}

#[derive(Default)]
pub(super) struct RunStatus {
    retry: Option<Retry>,
    shell: Option<Shell>,
    finished: Option<Result<BashExecutionMessage, String>>,
}

impl RunStatus {
    pub(super) fn retry(&mut self, attempt: u32, max_attempts: u32, delay_ms: u64, error: String) {
        self.retry = Some(Retry {
            attempt,
            max_attempts,
            until: Instant::now()
                .checked_add(Duration::from_millis(delay_ms))
                .unwrap_or_else(Instant::now),
            error,
        });
    }

    pub(super) fn end_retry(&mut self) {
        self.retry = None;
    }

    pub(super) fn shell(
        &mut self,
        command: String,
        output: async_channel::Receiver<String>,
        result: async_channel::Receiver<Result<BashExecutionMessage, String>>,
    ) {
        self.finished = None;
        self.shell = Some(Shell {
            command,
            output: output.into(),
            result: result.into(),
            tail: String::new(),
        });
    }

    pub(super) fn poll(&mut self, wake: &std::task::Waker) {
        let Some(shell) = &mut self.shell else { return };
        while let Ok(tail) = shell.output.poll(wake) {
            shell.tail = tail;
        }
        let result = match shell.result.poll(wake) {
            Ok(result) => Some(result),
            Err(async_channel::TryRecvError::Closed) => {
                Some(Err("Shell command worker stopped.".into()))
            }
            Err(async_channel::TryRecvError::Empty) => None,
        };
        if let Some(result) = result {
            self.finished = Some(result);
            self.shell = None;
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        if let Some(retry) = &self.retry {
            let left = retry.until.saturating_duration_since(Instant::now());
            let seconds = left.as_secs() + u64::from(left.subsec_nanos() != 0);
            ui.weak(format!(
                "Retrying ({}/{}) in {}s… {}",
                retry.attempt,
                retry.max_attempts,
                seconds,
                qt_core::util::shorten(retry.error.lines().next().unwrap_or_default(), 160)
            ));
            if !left.is_zero() {
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
        }
        if let Some(shell) = &self.shell {
            egui::CollapsingHeader::new(format!("Running shell · {}", shell.command))
                .default_open(true)
                .show(ui, |ui| {
                    if shell.tail.is_empty() {
                        ui.weak("Waiting for output…");
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("live-shell-output")
                            .max_height(150.)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(&shell.tail).selectable(true));
                            });
                    }
                });
        }
        if let Some(result) = &self.finished {
            let title = match result {
                Ok(message) if message.cancelled => {
                    format!("Shell cancelled · {}", message.command)
                }
                Ok(message) => match message.exit_code {
                    Some(code) if code != 0 => format!("Shell exited {code} · {}", message.command),
                    _ => format!("Shell · {}", message.command),
                },
                Err(_) => "Shell command failed".into(),
            };
            ui.collapsing(title, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("finished-shell-output")
                    .max_height(180.)
                    .show(ui, |ui| match result {
                        Ok(message) => {
                            ui.add(egui::Label::new(message.to_text()).selectable(true));
                        }
                        Err(error) => {
                            ui.add(egui::Label::new(error).selectable(true));
                        }
                    });
            });
            if ui.small_button("Dismiss shell result").clicked() {
                self.finished = None;
            }
        }
    }
}

pub(super) fn show_notice(ui: &mut egui::Ui, notice: &str) {
    // A rollback conflict can follow a long filesystem error. Keep the
    // recovery instructions visible even in the narrow Companion dock.
    if let Some(detail) = notice.strip_prefix("Approval failed · ") {
        ui.colored_label(ui.visuals().error_fg_color, "Approval failed");
        egui::ScrollArea::vertical()
            .id_salt("approval-error")
            .max_height(220.)
            .show(ui, |ui| {
                ui.add(egui::Label::new(detail).wrap().selectable(true));
            });
    } else if notice.contains('\n') || notice.len() > 240 {
        let title = qt_core::util::shorten(notice.lines().next().unwrap_or_default(), 100);
        ui.collapsing(title, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("command-output")
                .max_height(220.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(notice).selectable(true));
                });
        });
    } else {
        ui.add(egui::Label::new(notice).selectable(true));
    }
}
