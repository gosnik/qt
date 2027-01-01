//! Observe committed package state only while the dock is visible.
use super::{Manager, Runtime};
use egui::{Rect, Ui, vec2};
use qt_runtime::qt_extensions::workbench::workflow::{Binding, Run, Snapshot};
use std::time::Duration;
use tokio::sync::watch;

type Update = Option<Result<Snapshot, String>>;

#[derive(Default)]
pub(super) struct Panel {
    pub visible: bool,
    feed: Option<watch::Receiver<Update>>,
    run: String,
    step: String,
}

fn follow(ui: &Ui, runtime: &Runtime, binding: Binding) -> watch::Receiver<Update> {
    let (tx, rx) = watch::channel(None);
    let project = runtime.engine().cwd().to_owned();
    let manager = std::sync::Arc::new(Manager::new(runtime.agent_home()));
    let ctx = ui.ctx().clone();
    runtime.engine().spawn(async move {
        loop {
            let reader = binding.clone();
            let root = project.clone();
            let manager = manager.clone();
            let update = tokio::task::spawn_blocking(move || reader.read(&manager, &root))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            if tx.borrow().as_ref() != Some(&update) {
                tx.send_replace(Some(update));
                ctx.request_repaint();
            }
            tokio::select! {
                _ = tx.closed() => break,
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
    });
    rx
}

impl Panel {
    pub fn ui(&mut self, ui: &mut Ui, runtime: &Runtime, binding: &Binding) {
        self.visible = true;
        let feed = self
            .feed
            .get_or_insert_with(|| follow(ui, runtime, binding.clone()));
        let update = feed.borrow();
        let snapshot = match update.as_ref() {
            Some(Ok(data)) => data,
            Some(Err(e)) => {
                ui.weak("Workflow unavailable");
                ui.label(e);
                return;
            }
            None => {
                ui.weak("Loading workflow…");
                return;
            }
        };
        if snapshot.runs.is_empty() {
            ui.weak("No runs retained in this project.");
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Runs");
                ui.weak(format!("Storage revision {}", snapshot.revision));
            });
            if !snapshot.runs.iter().any(|r| r.id == self.run) {
                self.run
                    .clone_from(&snapshot.runs[snapshot.runs.len() - 1].id);
                self.step.clear();
            }
            ui.horizontal_wrapped(|ui| {
                for run in snapshot.runs.iter().rev() {
                    if ui.selectable_label(run.id == self.run, &run.id).clicked() {
                        self.run.clone_from(&run.id);
                        self.step.clear();
                    }
                }
            });
            if let Some(run) = snapshot.runs.iter().find(|r| r.id == self.run) {
                inspect(ui, run, &mut self.step);
            }
        });
    }
}

fn inspect(ui: &mut Ui, run: &Run, selected: &mut String) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong(&run.artifact_id);
        ui.weak(&run.status);
    });
    ui.label(format!("Revision · {}", run.artifact_revision));
    ui.label(format!("Evidence · {}", run.revision_evidence));
    if run.checklist.is_some() {
        ui.weak("Review acknowledged · identity, revision, no source read and outcome");
    } else if run.status == "collecting" {
        ui.weak("Awaiting review");
    }
    if let Some(reason) = &run.cancel_reason {
        ui.label(format!("Cancelled · {reason}"));
    }
    ui.separator();
    if run.steps.is_empty() {
        ui.weak("No steps recorded.");
        return;
    }
    ui.strong("Step dependencies");
    if !run.steps.iter().any(|s| s.id == *selected) {
        selected.clone_from(&run.steps[run.steps.len() - 1].id);
    }
    egui::ScrollArea::horizontal()
        .id_salt(&run.id)
        .show(ui, |ui| graph(ui, run, selected));
    if let Some(step) = run.steps.iter().find(|s| s.id == *selected) {
        ui.strong(&step.id);
        ui.label(&step.summary);
        for (title, links) in [
            ("Requires", step.depends_on.iter().collect::<Vec<_>>()),
            (
                "Used by",
                run.steps
                    .iter()
                    .filter(|s| s.depends_on.contains(&step.id))
                    .map(|s| &s.id)
                    .collect(),
            ),
        ] {
            if !links.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(title);
                    for id in links {
                        if ui.link(id).clicked() {
                            selected.clone_from(id);
                        }
                    }
                });
            }
        }
    }
}

// The storage reader validates that every dependency precedes its child.
// Place independent steps side by side and joins below their deepest parent.
fn graph(ui: &mut Ui, run: &Run, selected: &mut String) {
    let mut levels: Vec<usize> = Vec::new();
    let mut widths = vec![0usize; run.steps.len()];
    let parents = |i: usize| {
        run.steps[..i]
            .iter()
            .enumerate()
            .filter(move |(_, s)| run.steps[i].depends_on.contains(&s.id))
            .map(|(j, _)| j)
    };
    for i in 0..run.steps.len() {
        let depth = parents(i).map(|p| levels[p] + 1).max().unwrap_or(0);
        levels.push(depth);
        widths[depth] += 1;
    }
    let columns = widths.iter().copied().max().unwrap_or(1);
    let cell = (ui.available_width() / columns as f32).clamp(124., 174.);
    let w = (columns as f32 * cell).max(ui.available_width());
    let h = widths.iter().filter(|&&n| n > 0).count() as f32 * 62. - 20.;
    let bypass = levels
        .iter()
        .enumerate()
        .any(|(i, &depth)| parents(i).any(|j| depth > levels[j] + 1));
    let (_, area) = ui.allocate_space(vec2(w + if bypass { 16. } else { 0. }, h));
    let mut nodes: Vec<Rect> = Vec::new();
    let mut counts = vec![0usize; run.steps.len()];
    for (i, &depth) in levels.iter().enumerate() {
        let x = w / 2. + (counts[depth] as f32 - widths[depth] as f32 / 2.) * cell;
        counts[depth] += 1;
        let rect = Rect::from_min_size(
            area.min + vec2(x + 4., depth as f32 * 62. + 5.),
            vec2(cell - 8., 32.),
        );
        for (port, j) in parents(i).enumerate() {
            let active = run.steps[i].id == *selected || run.steps[j].id == *selected;
            let color = if active {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().weak_text_color()
            };
            let start = nodes[j].center_bottom();
            let fraction = (port + 1) as f32 / (run.steps[i].depends_on.len() + 1) as f32;
            let end = rect.left_top() + vec2(rect.width() * fraction, 0.);
            let stroke = egui::Stroke::new(1.5, color);
            let mut path = vec![start];
            if depth > levels[j] + 1 {
                // Long edges travel beside the graph, clear of intervening nodes.
                let lane = area.right() - 8.;
                path.extend([
                    start + vec2(0., 10.),
                    egui::pos2(lane, start.y + 10.),
                    egui::pos2(lane, end.y - 15.),
                    end - vec2(0., 15.),
                ]);
            }
            path.push(end - vec2(0., 7.));
            path.push(end);
            ui.painter().add(egui::Shape::line(path, stroke));
            for dx in [-3.5, 3.5] {
                ui.painter()
                    .line_segment([end + vec2(dx, -5.), end], stroke);
            }
        }
        nodes.push(rect);
    }
    for (step, rect) in run.steps.iter().zip(nodes) {
        let button = egui::Button::new(&step.id)
            .truncate()
            .selected(step.id == *selected);
        let response = ui.put(rect, button).on_hover_text(&step.summary);
        if response.clicked() {
            response.request_focus();
            selected.clone_from(&step.id);
        }
    }
}
