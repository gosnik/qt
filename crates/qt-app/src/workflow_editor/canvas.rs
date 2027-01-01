use egui::{FontId, Sense, Shape, Stroke, StrokeKind, pos2};
use qt_core::workflow::{BindingIssue, ConnectError, LinkState, Mismatch, ValueSpec};

use super::*;

struct Card {
    id: String,
    rect: Rect,
    bar: Rect,
    ports: Vec<Port>,
}

struct Port {
    endpoint: Endpoint,
    label: String,
    output: bool,
    center: Pos2,
    value: ValueSpec,
}

impl Project {
    pub(super) fn world(&self, canvas: Rect, pointer: Pos2) -> Position {
        let p = (pointer - canvas.min - self.pan) / self.zoom;
        Position { x: p.x, y: p.y }
    }

    pub(super) fn canvas_ui(&mut self, ui: &mut Ui, size: Vec2, enabled: bool) {
        let (rect, background) = ui.allocate_exact_size(size, Sense::click_and_drag());
        self.canvas = Some(rect);
        if enabled
            && let Some(node) = background.dnd_release_payload::<Node>()
            && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
        {
            self.add((*node).clone(), self.world(rect, pointer));
        }
        let paint = ui.painter().with_clip_rect(rect);
        paint.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
        let spacing = (20.0 * self.zoom).max(12.0);
        let offset = vec2(
            self.pan.x.rem_euclid(spacing),
            self.pan.y.rem_euclid(spacing),
        );
        let grid = ui.visuals().widgets.noninteractive.bg_stroke.color;
        let mut y = rect.top() + offset.y;
        while y < rect.bottom() {
            let mut x = rect.left() + offset.x;
            while x < rect.right() {
                paint.circle_filled(pos2(x, y), 0.8, grid);
                x += spacing;
            }
            y += spacing;
        }
        if background.dragged() {
            self.pan += ui.input(|i| i.pointer.delta());
        }
        if let Some(pointer) = background.hover_pos() {
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom != 1.0 {
                let old = self.world(rect, pointer);
                self.zoom = (self.zoom * zoom).clamp(0.35, 2.4);
                self.pan = pointer - rect.min - vec2(old.x, old.y) * self.zoom;
            }
        }
        let cards = self.cards(rect);
        let all_ports = || cards.iter().flat_map(|card| &card.ports);
        let find = |endpoint: &Endpoint, output| {
            all_ports().find(|p| p.endpoint == *endpoint && p.output == output)
        };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut hit_link = None;
        for (link, state) in self.doc.links.iter().zip(self.doc.link_states()) {
            if state == LinkState::Parked {
                continue;
            }
            let from = find(&link.from, true);
            let to = find(&link.to, false);
            let a = from.map(|p| p.center).or_else(|| {
                cards
                    .iter()
                    .find(|card| card.id == link.from.node)
                    .map(|card| card.bar.right_center())
            });
            let b = to.map(|p| p.center).or_else(|| {
                cards
                    .iter()
                    .find(|card| card.id == link.to.node)
                    .map(|card| card.bar.left_center())
            });
            let (Some(a), Some(b)) = (a, b) else { continue };
            let color = match state {
                LinkState::Active => from.map_or(grid, |p| port_color(ui, &p.value.kind)),
                _ => ui.visuals().error_fg_color,
            };
            let selected = self.selected_link.as_ref() == Some(link);
            let wire = curve(a, b);
            if pointer.is_some_and(|p| {
                wire.windows(2)
                    .any(|s| segment_distance(p, s[0], s[1]) < 6.0)
            }) {
                hit_link = Some(link.clone());
            }
            let stroke = Stroke::new(if selected { 4.0 } else { 2.0 }, color);
            if matches!(state, LinkState::Repair(_)) {
                for segment in wire.as_chunks::<2>().0 {
                    paint.line_segment(*segment, stroke);
                }
            } else {
                paint.add(Shape::line(wire, stroke));
            }
        }
        let stale = self
            .run
            .as_ref()
            .map(|run| self.doc.stale_nodes_since(&run.document));
        for card in &cards {
            for prompt in self.doc.nodes[&card.id].prompts.values() {
                if let Ok(sources) = prompt.output_bindings() {
                    for source in sources {
                        if let Some(port) = find(source, true) {
                            let wire = curve(port.center, card.bar.left_center());
                            let stroke = Stroke::new(1.4, port_color(ui, "text"));
                            for segment in wire.as_chunks::<2>().0 {
                                paint.line_segment(*segment, stroke);
                            }
                        }
                    }
                }
            }
        }
        if background.clicked() {
            self.selected = None;
            self.selected_link = hit_link;
            self.linking = None;
        }
        if let Some(source) = &self.linking
            && let (Some(port), Some(pointer)) =
                (find(source, true), pointer.filter(|p| rect.contains(*p)))
        {
            paint.add(Shape::line(
                curve(port.center, pointer),
                Stroke::new(1.5, port_color(ui, &port.value.kind)),
            ));
        }
        let mut start = None;
        let mut finish = None;
        for card in &cards {
            if !card.rect.intersects(rect) {
                continue;
            }
            let node = &self.doc.nodes[&card.id];
            let selected = self.selected.as_ref() == Some(&card.id);
            let visuals = ui.visuals();
            paint.rect(
                card.rect,
                6.0,
                visuals.panel_fill,
                Stroke::new(
                    if selected { 2.0 } else { 1.0 },
                    if selected {
                        visuals.selection.stroke.color
                    } else {
                        grid
                    },
                ),
                StrokeKind::Inside,
            );
            paint.rect_filled(card.bar.shrink(1.0), 5.0, visuals.widgets.inactive.bg_fill);
            let font = (13.0 * self.zoom).clamp(8.0, 24.0);
            let card_paint = paint.with_clip_rect(card.rect.intersect(rect).shrink(4.0));
            card_paint.text(
                card.bar.left_center() + vec2(9.0, 0.0),
                egui::Align2::LEFT_CENTER,
                &node.title,
                FontId::proportional(font),
                visuals.strong_text_color(),
            );
            if let Some(run) = &self.run
                && let Some(record) = run.nodes.get(&card.id)
            {
                let label = if stale.as_ref().is_some_and(|nodes| nodes.contains(&card.id)) {
                    "stale"
                } else {
                    status_label(&record.status)
                };
                card_paint.text(
                    card.rect.left_bottom() + vec2(9.0, -7.0),
                    egui::Align2::LEFT_BOTTOM,
                    label,
                    FontId::proportional(font * 0.85),
                    visuals.weak_text_color(),
                );
            }
            let response = ui.interact(
                card.bar.intersect(rect),
                ui.id().with(("card", &card.id)),
                Sense::click_and_drag(),
            );
            if response.clicked() || (response.drag_started() && enabled) {
                self.selected = Some(card.id.clone());
                self.selected_link = None;
            }
            if response.drag_started() && enabled {
                self.drag_before = Some(self.snapshot());
            }
            if response.dragged() && enabled {
                let delta = ui.input(|i| i.pointer.delta()) / self.zoom;
                let position = self
                    .doc
                    .positions
                    .entry(card.id.clone())
                    .or_insert(Position { x: 0.0, y: 0.0 });
                position.x += delta.x;
                position.y += delta.y;
            }
            if response.drag_stopped()
                && let Some(before) = self.drag_before.take()
            {
                self.commit(before);
            }

            for port in &card.ports {
                let radius = (4.5 * self.zoom).clamp(3.0, 10.0);
                let hot =
                    Rect::from_center_size(port.center, Vec2::splat((22.0 * self.zoom).max(17.0)));
                let r = ui.interact(
                    hot.intersect(rect),
                    ui.id().with((&card.id, &port.endpoint.port, port.output)),
                    Sense::click_and_drag(),
                );
                let color = port_color(ui, &port.value.kind);
                let compatible = !port.output
                    && self
                        .linking
                        .as_ref()
                        .and_then(|source| find(source, true))
                        .is_some_and(|a| port.value.accepts(&a.value).is_ok());
                paint.circle_filled(port.center, radius, color);
                if r.hovered() || compatible {
                    paint.circle_stroke(port.center, radius + 3.0, Stroke::new(1.2, color));
                }
                let (align, offset) = if port.output {
                    (egui::Align2::RIGHT_CENTER, -11.0)
                } else {
                    (egui::Align2::LEFT_CENTER, 11.0)
                };
                card_paint.text(
                    port.center + vec2(offset, 0.0),
                    align,
                    &port.label,
                    FontId::proportional(font * 0.9),
                    ui.visuals().text_color(),
                );
                if enabled {
                    if port.output && (r.clicked() || r.drag_started()) {
                        start = Some(port.endpoint.clone());
                    }
                    if !port.output
                        && (r.clicked()
                            || ui.input(|i| i.pointer.any_released())
                                && pointer.is_some_and(|p| hot.contains(p) && rect.contains(p)))
                    {
                        finish = Some(port.endpoint.clone());
                    }
                }
            }
        }
        if let Some(source) = start {
            self.linking = Some(source);
        }
        if let Some(target) = finish {
            self.finish_link(target);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.linking = None;
            self.pending_link = None;
            self.pending_model = None;
        }
    }

    fn cards(&self, canvas: Rect) -> Vec<Card> {
        self.doc
            .nodes
            .iter()
            .map(|(id, node)| {
                let p = self
                    .doc
                    .positions
                    .get(id)
                    .copied()
                    .unwrap_or(Position { x: 0.0, y: 0.0 });
                let origin = canvas.min + self.pan + vec2(p.x, p.y) * self.zoom;
                let width = 186.0 * self.zoom;
                let bar = Rect::from_min_size(origin, vec2(width, 31.0 * self.zoom));
                let mut ports = Vec::new();
                for (key, input) in &node.schema.inputs {
                    if node.prompts.contains_key(key) {
                        continue;
                    }
                    ports.push(Port {
                        endpoint: Endpoint {
                            node: id.clone(),
                            port: key.clone(),
                        },
                        label: input.label.clone(),
                        output: false,
                        center: pos2(
                            origin.x,
                            bar.bottom() + (15.0 + ports.len() as f32 * 23.0) * self.zoom,
                        ),
                        value: input.value.clone(),
                    });
                }
                for (key, output) in &node.schema.outputs {
                    ports.push(Port {
                        endpoint: Endpoint {
                            node: id.clone(),
                            port: key.clone(),
                        },
                        label: output.label.clone(),
                        output: true,
                        center: pos2(
                            origin.x + width,
                            bar.bottom() + (15.0 + ports.len() as f32 * 23.0) * self.zoom,
                        ),
                        value: output.value.clone(),
                    });
                }
                let rect = Rect::from_min_size(
                    origin,
                    vec2(width, (63.0 + ports.len() as f32 * 23.0) * self.zoom),
                );
                Card {
                    id: id.clone(),
                    rect,
                    bar,
                    ports,
                }
            })
            .collect()
    }

    pub(super) fn finish_link(&mut self, target: Endpoint) {
        let Some(from) = self.linking.take() else {
            return;
        };
        let replacement = Link { from, to: target };
        let mut test = self.doc.clone();
        match test.connect(replacement.clone(), None) {
            Ok(()) => self.connect(replacement, None),
            Err(ConnectError::Invalid(BindingIssue::Type(Mismatch::Format)))
                if self.png_conversion(&replacement).is_some() =>
            {
                self.selected = None;
                self.selected_link = Some(replacement);
                self.notice = None;
            }
            Err(qt_core::workflow::ConnectError::Invalid(
                qt_core::workflow::BindingIssue::Capacity,
            )) => {
                let state = self.doc.link_states();
                let occupied = self
                    .doc
                    .links
                    .iter()
                    .zip(state)
                    .filter(|(link, state)| {
                        link.to == replacement.to && *state == LinkState::Active
                    })
                    .map(|(link, _)| link.clone())
                    .collect::<Vec<_>>();
                if let [old] = occupied.as_slice() {
                    self.selected = Some(replacement.to.node.clone());
                    self.pending_link = Some((old.clone(), replacement));
                } else {
                    self.error("Input is full. Disconnect or replace an existing link.");
                }
            }
            Err(error) => self.error(error.to_string()),
        }
    }

    pub(super) fn png_conversion(&self, link: &Link) -> Option<(Workflow, String)> {
        let id = qt_core::util::short_id();
        let origin = Position { x: 0.0, y: 0.0 };
        let start = self.doc.positions.get(&link.from.node).unwrap_or(&origin);
        let end = self.doc.positions.get(&link.to.node).unwrap_or(&origin);
        let position = Position {
            x: (start.x + end.x) / 2.0,
            y: (start.y + end.y) / 2.0 + 65.0,
        };
        let doc = self
            .doc
            .preview_adapter_on_link(
                link,
                id.clone(),
                qt_core::workflow::providers::image_png::node(),
                position,
            )
            .ok()?;
        Some((doc, id))
    }

    pub(super) fn connect(&mut self, link: Link, old: Option<&Link>) {
        let before = self.snapshot();
        match self.doc.connect(link.clone(), old) {
            Ok(()) => {
                self.selected = Some(link.to.node);
                self.selected_link = None;
                self.notice = None;
                self.commit(before);
            }
            Err(error) => self.error(error.to_string()),
        }
    }
}

fn curve(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let dx = ((b.x - a.x).abs() * 0.46).clamp(24.0, 200.0);
    let one = a + vec2(dx, 0.0);
    let two = b - vec2(dx, 0.0);
    (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            let inv = 1.0 - t;
            (a.to_vec2() * inv.powi(3)
                + one.to_vec2() * (3.0 * inv * inv * t)
                + two.to_vec2() * (3.0 * inv * t * t)
                + b.to_vec2() * t.powi(3))
            .to_pos2()
        })
        .collect()
}

fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let delta = b - a;
    let ratio = ((p - a).dot(delta) / delta.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
    (p - (a + ratio * delta)).length()
}

fn port_color(ui: &Ui, kind: &str) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match (kind, dark) {
        ("text", true) => Color32::from_rgb(218, 166, 243),
        ("text", false) => Color32::from_rgb(117, 61, 152),
        ("image", true) => Color32::from_rgb(118, 181, 235),
        ("image", false) => Color32::from_rgb(27, 98, 153),
        ("mesh", true) => Color32::from_rgb(239, 180, 104),
        ("mesh", false) => Color32::from_rgb(151, 91, 18),
        _ => ui.visuals().hyperlink_color,
    }
}
