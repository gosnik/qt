//! Adapted from ChooseIt3D's Story canvas. The offscreen Bevy layer draws
//! the grid and connections, egui paints the rounded cards at display DPI.
use super::*;
use egui::{Align2, Color32, FontId, Pos2, Stroke, StrokeKind};

pub(super) struct Canvas<'a> {
    pub graph: &'a Graph,
    pub layout: &'a Layout,
    pub boxes: &'a [Rect],
    pub selected: &'a BTreeSet<String>,
    pub pose: &'a Pose,
}

fn output_anchor(rect: Rect, index: usize, zoom: f32) -> Pos2 {
    egui::pos2(
        rect.right(),
        rect.top() + (63. + index.min(MAX_ROWS - 1) as f32 * 23.) * zoom,
    )
}

fn grid(scene: &mut Scene, area: Rect, center: Pos2, zoom: f32, color: Color32) {
    let step = (32. * zoom).max(22.);
    let mut x = area.left() + (center.x - area.left()).rem_euclid(step);
    let mut y = area.top() + (center.y - area.top()).rem_euclid(step);
    while x < area.right() {
        scene.rect(
            Rect::from_min_size(egui::pos2(x, area.top()), vec2(1., area.height())),
            color,
            -1.,
        );
        x += step;
    }
    while y < area.bottom() {
        scene.rect(
            Rect::from_min_size(egui::pos2(area.left(), y), vec2(area.width(), 1.)),
            color,
            -1.,
        );
        y += step;
    }
}

fn wire(scene: &mut Scene, from: Pos2, to: Pos2, route: Option<f32>, color: Color32, width: f32) {
    let bend = vec2((to.x - from.x).abs().clamp(25., 106.) / 2., 0.);
    let mut curve = |[a, b, c, d]: [Pos2; 4]| {
        let mut prev = a;
        // A cubic's second derivative is bounded by six times the
        // largest second difference. Chord error is bounded by M/(8n²).
        // Aim for half a device pixel within the existing segment budget.
        let curvature = ((c - b) - (b - a))
            .length()
            .max(((d - c) - (c - b)).length());
        let steps = (1.5 * curvature * scene.pixels_per_point())
            .sqrt()
            .ceil()
            .clamp(1., 16.) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let u = 1. - t;
            let p = (a.to_vec2() * (u * u * u)
                + b.to_vec2() * (3. * u * u * t)
                + c.to_vec2() * (3. * u * t * t)
                + d.to_vec2() * (t * t * t))
                .to_pos2();
            scene.line(prev, p, color, width);
            prev = p;
        }
    };
    if let Some(y) = route {
        // Exit the source and approach the destination horizontally. Stay
        // outside both cards even on a recursive call or a long return wire.
        let turn = ((to.x - from.x).abs() * 0.1).clamp(14., 26.);
        let forward = from.x < to.x;
        let left = egui::pos2(from.x + turn, y);
        let right = egui::pos2(to.x - turn, y);
        let dir = vec2(if forward { turn } else { -turn }, 0.);
        curve([from, from + vec2(turn, 0.), left - dir * 0.6, left]);
        curve([left, left + dir, right - dir, right]);
        curve([right, right + dir * 0.6, to - vec2(turn, 0.), to]);
    } else {
        curve([from, from + bend, to - bend, to]);
    }
    for sign in [-1., 1.] {
        scene.line(to - vec2(4., 0.), to - vec2(10., sign * 3.5), color, width);
    }
}

impl Canvas<'_> {
    pub(super) fn render(
        &self,
        ui: &egui::Ui,
        viewport: &mut Viewport,
        owner: egui::Id,
        rect: Rect,
    ) {
        let v = ui.visuals();
        let rgb = Color32::from_rgb;
        let (bg, grid_color, line, accent, tile, selection, ink) = if v.dark_mode {
            (
                rgb(23, 29, 32),
                rgb(27, 33, 36),
                rgb(77, 106, 105),
                rgb(158, 231, 205),
                rgb(36, 45, 49),
                rgb(40, 65, 58),
                rgb(232, 239, 237),
            )
        } else {
            (
                rgb(241, 246, 245),
                rgb(234, 241, 240),
                rgb(136, 163, 157),
                rgb(18, 108, 85),
                Color32::WHITE,
                rgb(219, 243, 233),
                rgb(28, 51, 46),
            )
        };
        let zoom = self.layout.scale(self.pose);
        let local = Rect::from_min_size(Pos2::ZERO, rect.size());
        let mut scene = Scene::new(owner, rect.size(), ui.ctx().pixels_per_point(), bg);
        grid(
            &mut scene,
            local,
            local.center() + self.pose.offset,
            zoom,
            grid_color,
        );
        for (from, outputs) in self.layout.outputs.iter().enumerate() {
            for (row, &edge) in outputs.iter().enumerate() {
                let e = &self.graph.edges[edge];
                let source = self.boxes[from];
                let target = self.boxes[e.to];
                let active = self.selected.contains(&self.graph.nodes[from].id)
                    || self.selected.contains(&self.graph.nodes[e.to].id);
                let route = if source.right() >= target.left()
                    && source.y_range().intersects(target.y_range())
                {
                    Some(source.top().min(target.top()) - 22.)
                } else if source.right() < target.left() {
                    let corridor =
                        Rect::from_two_pos(output_anchor(source, row, zoom), target.left_center())
                            .expand(5.);
                    self.boxes
                        .iter()
                        .enumerate()
                        .filter(|(i, r)| *i != from && *i != e.to && r.intersects(corridor))
                        .map(|(_, r)| r.bottom() + 22.)
                        .reduce(f32::max)
                } else {
                    None
                };
                wire(
                    &mut scene,
                    output_anchor(source, row, zoom),
                    target.left_center(),
                    route,
                    if active { accent } else { line },
                    if active { 2. } else { 1.45 },
                );
            }
        }
        let painter = ui.painter_at(rect);
        if viewport.present(scene, &painter, rect) == crate::viewport::PresentResult::AtCapacity {
            return;
        }
        for (i, b) in self.boxes.iter().enumerate() {
            let card = b.translate(rect.min.to_vec2());
            if !card.intersects(rect) {
                continue;
            }
            let node = &self.graph.nodes[i];
            let selected = self.selected.contains(&node.id);
            let outline = if selected { accent } else { line };
            let radius = (10. * zoom).clamp(2., 14.);
            painter.rect_filled(
                card.translate(vec2(0., 3.)),
                radius,
                Color32::BLACK.gamma_multiply(if v.dark_mode { 0.22 } else { 0.07 }),
            );
            painter.rect(
                card,
                radius,
                if selected { selection } else { tile },
                Stroke::new(if selected { 2. } else { 1. }, outline),
                StrokeKind::Inside,
            );
            let outputs = &self.layout.outputs[i];
            let port = (4.4 * zoom).clamp(1.4, 6.);
            painter.circle_filled(card.left_center(), port, outline);
            for row in 0..outputs.len().min(MAX_ROWS) {
                painter.circle_filled(output_anchor(card, row, zoom), port, accent);
            }
            let body = painter.with_clip_rect(card.shrink(3.).intersect(rect));
            let text = |at: Pos2, align: Align2, label: &str, points: f32, color: Color32| {
                let font = FontId::proportional(points);
                let galley = body.layout(label.to_owned(), font, color, f32::INFINITY);
                let pos = align.anchor_size(at, galley.size()).min;
                body.galley(pos, galley, color);
            };
            if zoom < 0.58 {
                if card.width() > 40. {
                    text(
                        card.center(),
                        Align2::CENTER_CENTER,
                        &node.label,
                        (14. * zoom).max(10.),
                        ink,
                    );
                }
                continue;
            }
            let left = card.left() + 13. * zoom;
            text(
                card.min + vec2(13., 11.) * zoom,
                Align2::LEFT_TOP,
                &node.kind,
                (12. * zoom).clamp(10., 16.),
                accent,
            );
            let title = truncate(&node.label, 26);
            text(
                card.min + vec2(13., 30.) * zoom,
                Align2::LEFT_TOP,
                &title,
                (16. * zoom).clamp(13., 24.),
                ink,
            );
            for (row, &idx) in outputs.iter().take(MAX_ROWS).enumerate() {
                let edge = &self.graph.edges[idx];
                let label = if row == MAX_ROWS - 1 && outputs.len() > MAX_ROWS {
                    format!("+ {} more", outputs.len() - row)
                } else {
                    truncate(
                        &format!("{}  ·  {}", edge.label, self.graph.nodes[edge.to].label),
                        29,
                    )
                };
                let y = output_anchor(card, row, zoom).y;
                text(
                    egui::pos2(left, y),
                    Align2::LEFT_CENTER,
                    &label,
                    (12. * zoom).clamp(10., 17.),
                    v.weak_text_color(),
                );
            }
            if outputs.is_empty() {
                text(
                    egui::pos2(left, card.top() + 63. * zoom),
                    Align2::LEFT_CENTER,
                    "No outgoing links",
                    (12. * zoom).clamp(10., 17.),
                    v.weak_text_color(),
                );
            }
        }
    }
}
fn truncate(label: &str, max: usize) -> String {
    let short: String = label.chars().take(max).collect();
    if short.len() < label.len() {
        format!("{short}…")
    } else {
        short
    }
}
