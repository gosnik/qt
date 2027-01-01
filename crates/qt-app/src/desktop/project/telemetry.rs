//! A subscription exists only for the lifetime of the visible dock tab.
use super::{Manager, Runtime, kinematics};
use crate::viewport::Viewport;
use qt_runtime::qt_extensions::workbench::telemetry::{Binding, Frame, Pose};
use std::{collections::VecDeque, path::PathBuf, time::Duration};
use tokio::sync::watch;

type Update = Option<Result<Frame, String>>;

#[derive(Default)]
pub(super) struct Panel {
    pub visible: bool,
    feed: Option<watch::Receiver<Update>>,
    reveal: bool,
    trend: bool,
    history: VecDeque<(Pose, u64)>,
}

async fn receive(
    binding: Binding,
    manager: Manager,
    project: PathBuf,
    tx: &watch::Sender<Update>,
    ctx: &egui::Context,
) -> anyhow::Result<()> {
    let mut listener =
        tokio::task::spawn_blocking(move || binding.listen(manager, &project)).await??;
    tx.send_replace(Some(Ok(listener.frame().clone())));
    ctx.request_repaint();
    loop {
        let delay = if listener
            .frame()
            .pose
            .is_none_or(|p| p.received.elapsed() >= Duration::from_secs(2))
        {
            200
        } else {
            50
        };
        tokio::select! {
            _ = tx.closed() => return Ok(()),
            _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
        }
        let changed;
        (listener, changed) = tokio::task::spawn_blocking(move || {
            let changed = listener.poll()?;
            anyhow::Ok((listener, changed))
        })
        .await??;
        if changed && !tx.is_closed() {
            tx.send_replace(Some(Ok(listener.frame().clone())));
            ctx.request_repaint();
        }
    }
}

impl Panel {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport: &mut Viewport,
        runtime: &Runtime,
        binding: &Binding,
    ) {
        self.visible = true;
        let Some(feed) = &self.feed else {
            ui.strong("Joint telemetry");
            ui.label("Receive two joint angles over local UDP. No commands are sent.");
            if ui.button("Start listening").clicked() {
                let binding = binding.clone();
                let project = runtime.engine().cwd().to_owned();
                let manager = Manager::new(runtime.agent_home());
                let ctx = ui.ctx().clone();
                let (tx, rx) = watch::channel(None);
                self.feed = Some(rx);
                runtime.engine().spawn(async move {
                    if let Err(err) = receive(binding, manager, project, &tx, &ctx).await {
                        tx.send_replace(Some(Err(format!("{err:#}"))));
                        ctx.request_repaint();
                    }
                });
            }
            ui.weak("Leaving this tab closes the listener and clears the pose.");
            return;
        };
        let update = feed.borrow().clone();
        let mut stop = false;
        ui.horizontal_wrapped(|ui| {
            stop = ui
                .button(if matches!(update, Some(Err(_))) {
                    "Dismiss"
                } else {
                    "Stop"
                })
                .clicked();
            if let Some(Ok(frame)) = &update {
                ui.monospace(format!("127.0.0.1:{}", frame.port));
                if ui
                    .small_button("Copy setup")
                    .on_hover_text("Copy port and private stream key as JSON")
                    .clicked()
                {
                    ui.ctx().copy_text(
                        serde_json::json!({"port": frame.port, "stream":frame.stream}).to_string(),
                    );
                }
            }
        });
        if stop {
            *self = Self {
                visible: true,
                ..Default::default()
            };
            return;
        }
        let frame = match update {
            Some(Ok(frame)) => frame,
            Some(Err(err)) => {
                self.history.clear();
                ui.colored_label(ui.visuals().error_fg_color, err);
                return;
            }
            None => {
                ui.weak("Checking project access…");
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.trend, false, "Pose");
            ui.selectable_value(&mut self.trend, true, "Trend");
            ui.toggle_value(&mut self.reveal, "Show stream key");
        });
        if self.reveal {
            ui.monospace(&frame.stream);
        }
        ui.weak(format!(
            "{} missing · {} rejected",
            frame.missing, frame.rejected
        ));
        if let Some(pose) = frame.pose {
            let age = pose.received.elapsed();
            let timeout = Duration::from_secs(2);
            if age >= timeout {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Signal stale · showing last pose",
                );
            } else {
                ui.ctx().request_repaint_after(timeout - age);
            }
            if self
                .history
                .back()
                .is_none_or(|(last, _)| last.sequence != pose.sequence)
            {
                while self.history.len() >= 161
                    || self
                        .history
                        .front()
                        .is_some_and(|(old, _)| pose.received.duration_since(old.received) > WINDOW)
                {
                    self.history.pop_front();
                }
                self.history.push_back((pose, frame.missing));
            }
            let colors = [ui.visuals().hyperlink_color, ui.visuals().text_color()];
            ui.horizontal_wrapped(|ui| {
                ui.monospace(format!("#{}", pose.sequence));
                ui.colored_label(colors[0], format!("Shoulder {:.1}°", pose.angles[0]));
                ui.colored_label(colors[1], format!("Elbow {:.1}°", pose.angles[1]));
            });
            if self.trend {
                self.plot(ui, pose, colors);
            } else {
                kinematics::draw_pose(ui, viewport, pose.angles);
            }
        } else {
            ui.label("Waiting for a sample");
            ui.weak("Send stream, sequence, shoulder and elbow as JSON. Angles in degrees, −180 to 180.");
        }
    }

    // Plot one snapshot per painted update. Never bridge missing packets
    // or a prolonged silence, even if the sender resumes the sequence.
    fn plot(&self, ui: &mut egui::Ui, latest: Pose, colors: [egui::Color32; 2]) {
        ui.weak("Last 8 s of updates · −180° to 180°");
        let size = ui.available_size();
        if size.min_elem() < 20. {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 5., ui.visuals().extreme_bg_color);
        let bounds = rect.shrink(5.);
        let grid = ui.visuals().widgets.noninteractive.bg_stroke;
        for fraction in [0.25, 0.5, 0.75] {
            painter.hline(
                bounds.x_range(),
                bounds.top() + fraction * bounds.height(),
                grid,
            );
        }
        let x = |pose: Pose| {
            bounds.right()
                - bounds.width() * (latest.received - pose.received).as_secs_f32()
                    / WINDOW.as_secs_f32()
        };
        for (joint, color) in colors.into_iter().enumerate() {
            let point = |pose: Pose| {
                egui::pos2(
                    x(pose),
                    bounds.center().y - pose.angles[joint] * bounds.height() / 360.,
                )
            };
            for ((a, gaps), (b, next)) in self.history.iter().zip(self.history.iter().skip(1)) {
                if gaps == next && b.received.duration_since(a.received) < Duration::from_secs(2) {
                    painter.line_segment([point(*a), point(*b)], (1.6, color));
                }
            }
            painter.circle_filled(point(latest), 3., color);
        }
        if let Some(cursor) = response.hover_pos()
            && let Some((nearest, _)) = self.history.iter().min_by(|(a, _), (b, _)| {
                (x(*a) - cursor.x)
                    .abs()
                    .total_cmp(&(x(*b) - cursor.x).abs())
            })
            && (x(*nearest) - cursor.x).abs() < 10.
        {
            painter.vline(x(*nearest), bounds.y_range(), grid);
            response.on_hover_text(format!(
                "#{} · {:.2} s before latest
Shoulder {:.1}° · Elbow {:.1}°",
                nearest.sequence,
                (latest.received - nearest.received).as_secs_f32(),
                nearest.angles[0],
                nearest.angles[1]
            ));
        }
    }
}

const WINDOW: Duration = Duration::from_secs(8);
