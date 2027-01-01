//! A package-controlled, read-only view of the active Markdown revision.
//! Only identity and permission checks cross the worker boundary.
use super::*;
use qt_runtime::qt_extensions::workbench::UiLease;
use std::sync::Weak;

#[derive(PartialEq, Eq)]
struct Source {
    root: PathBuf,
    path: PathBuf,
    session: Revision,
    revision: Revision,
}

impl Source {
    fn current(files: &Files) -> Option<Self> {
        files.tool(ActionKind::DraftPreview)?;
        let doc = files.active()?;
        if !is_markdown(doc.path()) {
            return None;
        }
        Some(Self {
            root: files.access.as_ref()?.root().to_owned(),
            path: doc.path().to_owned(),
            session: doc.session(),
            revision: doc.revision(),
        })
    }
}

#[derive(Default)]
pub(super) struct Preview {
    requested: bool,
    visible: bool,
    source: Option<Source>,
    view: crate::views::Reference,
    pending: Option<Receiver<Result<Weak<UiLease>, String>>>,
    checked: Option<Instant>,
    error: Option<String>,
}

impl Files {
    pub fn preview_button(&mut self, ui: &mut egui::Ui) {
        if let Some(action) = self.tool(ActionKind::DraftPreview)
            && ui
                .add_enabled(
                    Source::current(self).is_some(),
                    egui::Button::new(&action.title),
                )
                .on_hover_text("Read the open Markdown draft alongside the editor")
                .on_disabled_hover_text("Open a Markdown draft first")
                .clicked()
        {
            self.draft_preview.requested = true;
        }
    }

    pub fn hide_draft_preview(&mut self) {
        self.draft_preview = Preview::default();
    }

    pub fn finish_preview_frame(&mut self) -> bool {
        let requested = std::mem::take(&mut self.draft_preview.requested);
        if !std::mem::take(&mut self.draft_preview.visible) && !requested {
            self.hide_draft_preview();
        }
        requested
    }

    pub fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let Some(source) = Source::current(self) else {
            self.hide_draft_preview();
            ui.weak("Open a Markdown draft to preview it here.");
            return;
        };
        let mut preview = std::mem::take(&mut self.draft_preview);
        preview.visible = true;
        preview.show(ui, self, source);
        self.draft_preview = preview;
    }
}

impl Preview {
    fn check(&mut self, ui: &egui::Ui, files: &Files) {
        let check =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::DraftPreview);
        let ctx = ui.ctx().clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        files.engine.spawn(async move {
            if tx.is_closed() {
                return;
            }
            let result = tokio::task::spawn_blocking(check)
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
                .map(Arc::new);
            let reply = result.as_ref().map(Arc::downgrade).map_err(Clone::clone);
            if tx.try_send(reply).is_ok() {
                ctx.request_repaint();
                let _ = tokio::time::timeout(Duration::from_secs(1), tx.closed()).await;
            }
            drop(result);
        });
    }

    fn show(&mut self, ui: &mut egui::Ui, files: &Files, source: Source) {
        if self.source.as_ref() != Some(&source) {
            // The lease authorizes this project's binding only. It carries no
            // document data. Coalesce rapid edits behind one in-flight check,
            // then borrow only the current revision while holding the lease.
            // Project changes and registration reloads drop this entire state.
            self.checked = None;
            self.source = Some(source);
        }
        if let Some(error) = &self.error {
            ui.weak(error);
            return;
        }
        let mut guard = None;
        let first = self.checked.is_none();
        if let Some(rx) = &self.pending {
            let reply = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(async_channel::TryRecvError::Empty) => None,
                Err(_) => Some(Err("Preview check stopped".into())),
            };
            if let Some(reply) = reply {
                guard = match reply {
                    Ok(lease) => lease.upgrade(),
                    Err(error) => {
                        self.error = Some(error);
                        self.view = Default::default();
                        None
                    }
                };
                self.pending = None;
                self.checked = guard.as_ref().map(|_| Instant::now());
            }
        }
        if let Some(error) = &self.error {
            ui.weak(error);
            return;
        }
        const INTERVAL: Duration = Duration::from_secs(2);
        if self.pending.is_none() && self.checked.is_none_or(|at| at.elapsed() >= INTERVAL) {
            self.check(ui, files);
        }
        if let Some(at) = self.checked {
            if self.pending.is_none() {
                ui.ctx()
                    .request_repaint_after(INTERVAL.saturating_sub(at.elapsed()));
            }
            self.view.draft(ui, files, first);
        } else {
            ui.weak("Checking draft access…");
        }
        drop(guard);
    }
}
