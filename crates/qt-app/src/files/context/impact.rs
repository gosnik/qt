//! Explicit local audit. This view does not depend on a configured model.
use super::*;
use qt_novel::story_context::{PreviewAccess, PreviewReport, preview_report};

#[derive(Default)]
pub(super) struct Panel {
    pending: Option<Receiver<Result<PreviewReport>>>,
    access: Option<PreviewAccess>,
    report: Option<PreviewReport>,
    error: String,
    page: usize,
}

impl Panel {
    fn scan(&mut self, files: &Files, access: PreviewAccess) {
        let Some(editor) = files.access.clone() else {
            return;
        };
        let mut paths: Vec<_> = files
            .documents
            .iter()
            .map(|d| d.path().to_owned())
            .collect();
        let book = files.novel.clone();
        let check =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::StoryContext);
        let (tx, rx) = async_channel::bounded(1);
        *self = Self {
            pending: Some(rx),
            access: Some(access),
            ..Default::default()
        };
        files.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || -> Result<_> {
                paths.extend(
                    editor
                        .find_files()?
                        .into_iter()
                        .filter(|path| is_markdown(path)),
                );
                if let Some(book) = book {
                    paths.extend(book.scenes.iter().map(|s| s.path()));
                }
                let lease = check().map_err(anyhow::Error::msg)?;
                if access.routes {
                    lease.require(ActionKind::Preview)?;
                    lease.require(ActionKind::Branches)?;
                }
                if access.threads {
                    lease.require(ActionKind::StoryBible)?;
                }
                if access.style {
                    lease.require(ActionKind::WriterStyle)?;
                }
                preview_report(editor.root(), &paths, access)
            })
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
            let _ = tx.send(result).await;
        });
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, files: &mut Files) {
        let access = PreviewAccess {
            routes: files.tool(ActionKind::Preview).is_some()
                && files.tool(ActionKind::Branches).is_some(),
            threads: files.tool(ActionKind::StoryBible).is_some(),
            style: files.tool(ActionKind::WriterStyle).is_some(),
        };
        if self.access.is_some_and(|old| old != access) {
            *self = Default::default();
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(report)) => self.report = Some(report),
                Ok(Err(err)) => self.error = format!("{err:#}"),
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(_) => self.error = "Task check stopped.".into(),
            }
            self.pending = None;
        }
        if ui.button("Check saved inputs").clicked() {
            self.scan(files, access);
            return;
        }
        ui.weak("Checks files on disk at scan time. Reopen each preview to check its exact scope and working text.");
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
        let Some(report) = &self.report else { return };
        if report.limited {
            ui.weak("Scan limit reached. Results are partial.");
        }
        if report.legacy + report.invalid + report.restricted > 0 {
            ui.weak(format!(
                "{} older · {} unreadable · {} restricted",
                report.legacy, report.invalid, report.restricted
            ));
        }
        let count = report.tasks.len();
        let affected = report
            .tasks
            .iter()
            .filter(|t| !t.changed.is_empty())
            .count();
        ui.strong(format!("{count} tasks · {affected} with changed inputs"));
        const PAGE: usize = 6;
        if count > PAGE {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.label(format!("{} / {}", self.page + 1, count.div_ceil(PAGE)));
                if ui
                    .add_enabled((self.page + 1) * PAGE < count, egui::Button::new("Next"))
                    .clicked()
                {
                    self.page += 1;
                }
            });
        }
        for item in report.tasks.iter().skip(self.page * PAGE).take(PAGE) {
            ui.separator();
            let task = match item.task {
                Task::LineEdit => "Line edit",
                Task::Continue => "Continue",
                Task::Review => "Continuity",
                Task::Style => "Style",
                Task::Extract => "Speakers & events",
                Task::Pacing => "Pacing",
                Task::Plan => "Plan",
            };
            ui.label(format!("{task} · {}", item.id));
            if let Some(path) = &item.document {
                if ui.link(path.display().to_string()).clicked() {
                    files.open_source(path.clone());
                }
            } else {
                ui.weak("Working file unavailable.");
            }
            if item.unavailable > 0 {
                ui.weak(format!("{} inputs could not be checked", item.unavailable));
            }
            if item.changed.is_empty() && item.unavailable == 0 {
                ui.weak("No disk changes found");
            }
            for path in item.changed.iter().take(5) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Changed · {}", path.display()),
                );
            }
            if item.changed.len() > 5 {
                ui.weak(format!("{} more changed inputs", item.changed.len() - 5));
            }
        }
    }
}
