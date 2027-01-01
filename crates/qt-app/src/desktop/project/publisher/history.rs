//! Browse private script snapshots without re-opening sources or changing the plan.
use super::{Binding, Panel, Runtime, Ui, Update, authoring::precise};
pub(super) use qt_runtime::qt_extensions::workbench::publisher::authoring::ScriptSnapshot as Snapshot;

impl Panel {
    pub(super) fn earlier_script(&mut self, runtime: &Runtime, binding: &Binding) {
        let book = self.plan.book.clone();
        let previous = self.plan.previous.clone();
        self.job(runtime, binding, move |b, m, r| {
            Ok(Update::PreviousScript(Box::new(b.previous_script(
                m,
                r,
                &book,
                previous.as_deref(),
            )?)))
        });
    }

    pub(super) fn script_history(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        let Some(snapshot) = &self.plan.previous else {
            return;
        };
        ui.strong(format!(
            "Previous scripts · v{} · read only",
            snapshot.version
        ));
        let (back, earlier) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.button("Back to script").clicked(),
                    snapshot.previous_script.is_some() && ui.button("Earlier script").clicked(),
                )
            })
            .inner;
        if back {
            self.plan.previous = None;
            return;
        }
        if earlier {
            self.earlier_script(runtime, binding);
            return;
        }
        ui.label(&snapshot.script.brief);
        ui.weak("Saved references only. Source files and video have not been opened.");
        for (index, beat) in snapshot.script.beats.iter().enumerate() {
            ui.push_id(&beat.id, |ui| {
                ui.separator();
                ui.strong(format!("{} · {}", index + 1, beat.title));
                ui.label(&beat.line);
                ui.weak(format!(
                    "{} s · cues {}–{} · {}",
                    beat.seconds,
                    beat.cue.saturating_add(1),
                    beat.last().saturating_add(1),
                    beat.source
                ));
                for item in &beat.claims {
                    ui.strong(&item.claim);
                    if item.quote.is_empty() {
                        ui.weak("Unsourced claim");
                    } else {
                        ui.label(&item.quote);
                    }
                }
                for shot in &beat.shots {
                    let required = if shot.required { " · required" } else { "" };
                    ui.label(format!("{} · {:?}{required}", shot.role, shot.status));
                    if let Some(range) = &shot.footage {
                        ui.weak(format!(
                            "{} · {}–{}",
                            range.path,
                            precise(range.start_ms),
                            precise(range.end_ms)
                        ));
                    }
                }
                ui.collapsing("IDs and source revisions", |ui| {
                    ui.monospace(&beat.id);
                    if let Some(hash) = snapshot.sources.get(&beat.source) {
                        ui.monospace(hash);
                    }
                    for shot in &beat.shots {
                        ui.monospace(&shot.id);
                        if let Some(range) = &shot.footage {
                            ui.monospace(&range.hash);
                        }
                    }
                });
            });
        }
    }
}
