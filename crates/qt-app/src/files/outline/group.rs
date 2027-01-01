//! Reversible, reviewed changes to open drafts. Disk saves stay per-document.
use super::*;
use anyhow::{Result, ensure};
use qt_core::documents::DraftChange;

type Baselines = Vec<ContentRevision>;

pub(in crate::files) struct History {
    changes: Vec<DraftChange>,
    pin: story::Pin,
    redo: bool,
}

pub(super) struct Exchange {
    group: Arc<History>,
    baselines: Baselines,
}

impl Exchange {
    pub(super) fn apply(
        changes: Vec<DraftChange>,
        pin: &story::Pin,
        baselines: Baselines,
    ) -> Response {
        Response::Exchange(Self {
            group: Arc::new(History {
                changes,
                pin: pin.clone(),
                redo: true,
            }),
            baselines,
        })
    }

    // The saved baseline can advance between Apply and Undo, e.g. via autosave.
    // Check the current baseline, never infer an external change is our save.
    pub(super) fn verify(self, source: &Source, lease: &UiLease) -> Result<Response> {
        lease.require(ActionKind::StoryBible)?;
        if self.group.pin.route.is_some() {
            lease.require(ActionKind::Preview)?;
        }
        self.group.pin.verify(&source.root)?;
        let access = EditorFiles::open(&source.root)?;
        for (change, baseline) in self.group.changes.iter().zip(&self.baselines) {
            ensure!(
                ContentRevision::from_contents(&access.load(&change.path)?.contents) == *baseline,
                "{} changed on disk. Review the drafts first.",
                change.path.display()
            );
        }
        self.group.pin.verify(&source.root)?;
        Ok(Response::Exchange(self))
    }

    pub(super) fn commit(self, files: &mut Files, ctx: &egui::Context) -> Result<()> {
        let _guard = files
            .writes
            .clone()
            .try_write_owned()
            .map_err(|_| anyhow::anyhow!("Wait for the current save to finish."))?;
        ensure!(
            self.group.baselines(files).as_ref() == Some(&self.baselines),
            "A draft changed. Review the name change again."
        );
        let inverse = files
            .documents
            .exchange(self.group.changes.clone())
            .map_err(|_| anyhow::anyhow!("Drafts changed. Review the name change again."))?;
        for change in &inverse {
            if let Some(doc) = files.documents.get(&change.path) {
                let range = files
                    .recovery
                    .cursors
                    .get(&change.path)
                    .copied()
                    .unwrap_or_default();
                page::checkpoint_group(ctx, doc, range, &change.text);
            }
            if files.reading.autosave_enabled() {
                files
                    .autosave
                    .note_edit(&change.path, change.version.revision);
            }
        }
        files.notice = format!("Updated {} drafts together", inverse.len());
        files.name_history = Some(Arc::new(History {
            changes: inverse,
            pin: self.group.pin.clone(),
            redo: !self.group.redo,
        }));
        ctx.request_repaint();
        Ok(())
    }
}

impl History {
    fn baselines(&self, files: &Files) -> Option<Baselines> {
        self.changes
            .iter()
            .map(|change| {
                let doc = files.documents.get(&change.path)?;
                if doc.version() != change.version || doc.conflict() || doc.saving() {
                    return None;
                }
                doc.baseline().cloned()
            })
            .collect()
    }
}

impl Outline {
    pub(super) fn history_button(&mut self, ui: &mut egui::Ui, files: &Files, source: &Source) {
        let Some(group) = &files.name_history else {
            return;
        };
        if !group.changes.iter().any(|c| c.path == source.path) {
            return;
        }
        let title = if group.redo {
            "Redo name change"
        } else {
            "Undo name change"
        };
        let baselines = group.baselines(files);
        let ready = self.pending.is_none() && baselines.is_some();
        if ui
            .add_enabled(
                ready,
                egui::Button::new(format!("{title} · {} drafts", group.changes.len())),
            )
            .on_disabled_hover_text("All drafts must be open, unchanged and finished saving.")
            .on_hover_ui(|ui| {
                for change in &group.changes {
                    ui.label(change.path.display().to_string());
                }
            })
            .clicked()
            && let Some(baselines) = baselines
        {
            self.start(
                ui,
                files,
                source.clone(),
                Request::Exchange(Exchange {
                    group: group.clone(),
                    baselines,
                }),
            );
        }
    }
}
