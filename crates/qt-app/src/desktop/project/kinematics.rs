//! Local two-link forward kinematics. No device connection or commands.
use crate::viewport::{Scene, Viewport};
use egui::{Rect, Vec2, vec2};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Arm {
    pub visible: bool,
    playing: bool,
    rate: Option<u32>,
    angles: [f32; 2],
    selected_joint: usize,
    checkpoint: Option<[f32; 2]>,
    last: Option<Instant>,
}

impl Arm {
    pub fn navigator(&mut self, ui: &mut egui::Ui) {
        ui.strong("Local arm");
        ui.small("Two-link simulated robot");
        ui.horizontal_wrapped(|ui| {
            for (index, name) in ["Shoulder", "Elbow"].into_iter().enumerate() {
                if ui
                    .selectable_label(self.selected_joint == index, name)
                    .clicked()
                {
                    self.selected_joint = index;
                }
            }
        });
        ui.small(format!(
            "Run: {} · {} Hz",
            if self.playing { "playing" } else { "paused" },
            self.rate.unwrap_or(30)
        ));
    }

    pub fn context(&self, ui: &mut egui::Ui) {
        let name = ["Shoulder", "Elbow"][self.selected_joint.min(1)];
        ui.strong(format!("{name} state"));
        ui.label(format!(
            "Angle: {:+.1}°",
            self.angles[self.selected_joint.min(1)]
        ));
        ui.small("Limit: −180° to +180°");
        ui.small(if self.playing {
            "Simulation is running locally."
        } else {
            "Simulation is paused."
        });
    }

    pub fn review(&mut self, ui: &mut egui::Ui) {
        ui.strong("Simulation review");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Checkpoint pose").clicked() {
                self.checkpoint = Some(self.angles);
            }
            if ui
                .add_enabled(
                    self.checkpoint.is_some(),
                    egui::Button::new("Restore checkpoint"),
                )
                .clicked()
                && let Some(pose) = self.checkpoint
            {
                self.angles = pose;
                self.playing = false;
            }
        });
        let before = self
            .checkpoint
            .map(|pose| format!("{:+.1}°, {:+.1}°", pose[0], pose[1]))
            .unwrap_or_else(|| "none".into());
        ui.small(format!("Before: {before}"));
        ui.small(format!(
            "After: {:+.1}°, {:+.1}°",
            self.angles[0], self.angles[1]
        ));
        ui.weak("Simulation only. Hardware control is unavailable.");
    }

    pub fn hide(&mut self) {
        self.last = None;
        self.visible = false;
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, viewport: &mut Viewport) {
        self.visible = true;
        let hz = *self.rate.get_or_insert(30);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                self.playing = !self.playing;
            }
            egui::ComboBox::from_id_salt("preview-rate")
                .selected_text(format!("{hz} Hz"))
                .show_ui(ui, |ui| {
                    for rate in [15, 30, 60, 120] {
                        ui.selectable_value(&mut self.rate, Some(rate), format!("{rate} Hz"));
                    }
                });
            ui.weak("Local simulation");
        });
        // A rate change starts a new clock at the displayed pose. Carrying
        // across grids can delay the first update at the faster rate.
        let selected = self.rate.unwrap_or(hz);
        if selected != hz {
            self.last = None;
        }
        for (i, label) in ["Shoulder", "Elbow"].iter().enumerate() {
            if ui
                .add(
                    egui::Slider::new(&mut self.angles[i], -180.0..=180.0)
                        .suffix("°")
                        .text(*label),
                )
                .changed()
            {
                self.playing = false;
            }
        }
        if self.playing {
            viewport.request_rate(selected);
            // Bevy can supply egui with the previous render's timestamp.
            // Sample this wake directly so an extra input frame does not
            // defer the next pose until a later simulation tick.
            let now = Instant::now();
            let last = self.last.get_or_insert(now);
            let elapsed = now.saturating_duration_since(*last).as_secs_f64();
            // Allow a wake in the final quarter of the tick to present the
            // next pose. Carry the signed remainder so early wakes cannot
            // compound into faster rotation.
            let steps = (elapsed * f64::from(selected) + 0.25).floor();
            if steps >= 1. {
                let dt = steps / f64::from(selected);
                *last += Duration::from_secs_f64(dt);
                self.angles[0] =
                    (self.angles[0] + 180. + dt.min(0.2) as f32 * 36.).rem_euclid(360.) - 180.;
            }
        } else {
            self.last = None;
        }
        draw_pose(ui, viewport, self.angles);
    }
}

pub(super) fn draw_pose(ui: &mut egui::Ui, viewport: &mut Viewport, angles: [f32; 2]) {
    let [a, b] = angles.map(f32::to_radians);
    let elbow = Vec2::angled(-a) * 0.55;
    let tip = elbow + Vec2::angled(-a - b) * 0.45;
    ui.monospace(format!("Tip    x {:+.3}    y {:+.3}", tip.x, -tip.y));
    let size = ui.available_size();
    if size.min_elem() < 16. {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut scene = Scene::new(
        ui.id().with("arm"),
        size,
        ui.ctx().pixels_per_point(),
        ui.visuals().extreme_bg_color,
    );
    let center = (size * 0.5).to_pos2();
    let scale = size.min_elem() * 0.43;
    let grid = ui.visuals().widgets.noninteractive.bg_stroke.color;
    for i in -5..=5 {
        let offset = i as f32 * scale / 5.;
        scene.line(
            center + vec2(-scale, offset),
            center + vec2(scale, offset),
            grid,
            1.,
        );
        scene.line(
            center + vec2(offset, -scale),
            center + vec2(offset, scale),
            grid,
            1.,
        );
    }
    let joint = center + elbow * scale;
    let end = center + tip * scale;
    scene.line(center, joint, ui.visuals().text_color(), 8.);
    scene.line(joint, end, ui.visuals().hyperlink_color, 6.);
    for p in [center, joint, end] {
        scene.rect(
            Rect::from_center_size(p, Vec2::splat(12.)),
            ui.visuals().hyperlink_color,
            1.,
        );
    }
    viewport.present(scene, ui.painter(), rect);
}
