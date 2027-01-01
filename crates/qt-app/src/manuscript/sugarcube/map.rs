//! Build from the same typed link tree as the player, without choosing a route.
use super::*;
use egui::{Align2, FontId, Sense, Stroke, StrokeKind, Vec2, vec2};
use qt_novel::sugarcube::Route;

struct Node {
    index: usize,
    position: (i32, i32),
    routes: Vec<Route>,
}

pub(super) struct Map {
    pub(super) unresolved: Vec<String>,
    inventory_items: BTreeMap<String, Vec<String>>,
    initial: BTreeMap<String, serde_json::Value>,
    values: BTreeMap<String, serde_json::Value>,
    nodes: Vec<Node>,
    indices: BTreeMap<String, usize>,
    start: String,
    layout: Vec<Vec2>,
    size: Vec2,
}

impl Map {
    pub(super) fn build(source: &TwineSource) -> Result<Self> {
        let mut unresolved = Vec::new();
        let mut routes = BTreeMap::<String, Vec<Route>>::new();
        let mut inventory_items = BTreeMap::new();
        let initial = if source.format() == TwineFormat::Harlowe339 {
            for r in source.harlowe_references()? {
                if let Some(target) = r.target {
                    let scope = if r.conditional { "Hook" } else { "Literal" };
                    routes.entry(r.passage).or_default().push(Route {
                        label: format!("{scope} · {}", r.construct),
                        target,
                        conditions: vec![],
                        effects: vec![],
                    });
                } else {
                    unresolved.push(format!(
                        "{} · line {} · {} · bytes {}–{}",
                        r.passage, r.line, r.construct, r.span.start, r.span.end
                    ));
                }
            }
            BTreeMap::new()
        } else {
            let story = source.sugarcube()?;
            inventory_items = story.inventory_items();
            for p in source.passages() {
                routes.insert(p.name.clone(), story.routes(&p.name));
            }
            story.player().page().variables
        };
        let mut indices = BTreeMap::new();
        let mut nodes = vec![];
        for (index, p) in source.passages().iter().enumerate() {
            if !p.is_playable_for(source.format()) || p.is_script() {
                continue;
            }
            let position = p.metadata["position"]
                .as_str()
                .and_then(|s| s.split_once(','))
                .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
                .unwrap_or(((index % 4) as i32 * 150, (index / 4) as i32 * 150));
            indices.insert(p.name.clone(), nodes.len());
            nodes.push(Node {
                index,
                position,
                routes: routes.remove(&p.name).unwrap_or_default(),
            });
        }
        // Keep relative imported distances where possible. Give coincident
        // and missing coordinates their own hit targets without editing tags.
        let axis = |f: fn(&Node) -> i32, span: f64| {
            let min = nodes.iter().map(f).min().unwrap_or(0) as f64;
            let max = nodes.iter().map(f).max().unwrap_or(0) as f64;
            move |n: &Node| {
                ((f(n) as f64 - min)
                    * (span / (max - min).max(1.))
                        .clamp(0.48, 1.0)
                        .min(4096. / (max - min).max(1.))) as f32
            }
        };
        let x = axis(|n| n.position.0, 192.);
        let y = axis(|n| n.position.1, 112.);
        let mut size = vec2(78., 80.);
        let mut layout = Vec::<Vec2>::new();
        for n in &nodes {
            let mut point = vec2(x(n), y(n));
            let mut occupied = layout
                .iter()
                .filter(|p| (p.x - point.x).abs() < 74.)
                .map(|p| p.y)
                .collect::<Vec<_>>();
            occupied.sort_by(f32::total_cmp);
            for y in occupied {
                if (y - point.y).abs() < 56. {
                    point.y = y + 56.;
                }
            }
            layout.push(point);
            size = size.max(point + vec2(78., 80.));
        }
        Ok(Self {
            unresolved,
            inventory_items,
            values: initial.clone(),
            initial,
            layout,
            size,
            nodes,
            indices,
            start: source.metadata()["start"]
                .as_str()
                .unwrap_or("Start")
                .into(),
        })
    }

    pub(super) fn test_controls(
        &mut self,
        ui: &mut egui::Ui,
        entry: &str,
    ) -> Option<BTreeMap<String, serde_json::Value>> {
        if !self.indices.contains_key(entry) {
            return None;
        }
        let mut start = false;
        ui.collapsing("Test from here", |ui| {
            ui.strong(entry);
            ui.weak("Temporary values for this test only.");
            for (key, value) in &mut self.values {
                ui.push_id(key, |ui| {
                    let name = format!("${key}");
                    if let serde_json::Value::Bool(flag) = value {
                        ui.checkbox(flag, name);
                    } else if let Some(items) = value.as_array_mut() {
                        ui.strong(format!("{name} · inventory"));
                        let choices = self
                            .inventory_items
                            .get(key)
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        if choices.is_empty() {
                            ui.weak("No named items in the story.");
                        }
                        ui.horizontal_wrapped(|ui| {
                            for item in choices {
                                let mut held =
                                    items.iter().any(|v| v.as_str() == Some(item.as_str()));
                                if ui.checkbox(&mut held, item.as_str()).changed() {
                                    if held {
                                        items.push(item.clone().into());
                                    } else {
                                        items.retain(|v| v.as_str() != Some(item.as_str()));
                                    }
                                }
                            }
                        });
                    } else if let Some(mut count) =
                        value.as_i64().and_then(|v| i32::try_from(v).ok())
                    {
                        ui.horizontal_wrapped(|ui| {
                            let label = ui.label(name);
                            if ui
                                .add(egui::DragValue::new(&mut count))
                                .labelled_by(label.id)
                                .changed()
                            {
                                *value = count.into();
                            }
                        });
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                start = ui.button("Start test").clicked();
                if ui.button("Reset variables").clicked() {
                    self.values.clone_from(&self.initial);
                }
            });
        });
        start.then(|| self.values.clone())
    }

    pub(super) fn ui(
        &self,
        ui: &mut egui::Ui,
        draft: &mut Draft,
        test_match: Option<&Issue>,
        reveal: bool,
    ) {
        let passages = draft.source.passages();
        let selected = draft.selected;
        let mut next = selected;
        let visuals = ui.visuals();
        let bg = visuals.extreme_bg_color;
        let border = visuals.widgets.noninteractive.bg_stroke.color;
        let fill = visuals.panel_fill;
        let ink = visuals.text_color();
        let accent = visuals.hyperlink_color;
        let marker = visuals.warn_fg_color;
        let selected_fill = visuals.selection.bg_fill;
        let size = self.size.max(vec2(ui.available_width(), 192.));
        egui::ScrollArea::both()
            .id_salt("story-map")
            .max_height(212.)
            .show(ui, |ui| {
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let painter = ui.painter_at(area);
                painter.rect_filled(area, 7, bg);
                let origin = area.min + vec2(39., 40.) + (size - self.size) * 0.5;
                let positions = self.layout.iter().map(|p| origin + *p).collect::<Vec<_>>();
                for (i, n) in self.nodes.iter().enumerate() {
                    let from = positions[i];
                    let mut repeats = BTreeMap::<usize, usize>::new();
                    for route in &n.routes {
                        if let Some(&to) = self.indices.get(&route.target) {
                            *repeats.entry(to).or_default() += 1;
                        }
                    }
                    for (j, count) in repeats {
                        let to = positions[j];
                        let color = if n.index == selected {
                            accent
                        } else {
                            ink.gamma_multiply(0.45)
                        };
                        let line = Stroke::new(1.4, color);
                        if i == j {
                            let c = from - vec2(0., 17.);
                            painter.circle_stroke(c, 12., line);
                            painter.arrow(c + vec2(12., -2.), vec2(0., 8.), line);
                        } else if from.distance(to) > 1. {
                            let unit = (to - from).normalized();
                            let distance = 1. / (unit.x.abs() / 31.).max(unit.y.abs() / 12.);
                            let end = to - unit * distance;
                            if from.distance(to) > 2. * distance {
                                let head = (from.distance(to) - 2. * distance).min(23.);
                                let stem = end - unit * head;
                                painter.line_segment([from + unit * distance, stem], line);
                                painter.arrow(stem, unit * head, line);
                            }
                            if count > 1 {
                                let mid = from.lerp(to, 0.5);
                                painter.circle_filled(mid, 8., bg);
                                painter.text(
                                    mid,
                                    Align2::CENTER_CENTER,
                                    count,
                                    FontId::proportional(11.),
                                    color,
                                );
                            }
                        }
                    }
                }
                for (n, center) in self.nodes.iter().zip(positions) {
                    let p = &passages[n.index];
                    let rect = egui::Rect::from_center_size(center, Vec2::new(62., 24.));
                    let response =
                        ui.interact(rect, ui.id().with(("passage-map", &p.id)), Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &p.name)
                    });
                    let chosen = selected == n.index;
                    if reveal && chosen {
                        ui.scroll_to_rect(rect, None);
                    }
                    if response.clicked() {
                        next = n.index;
                    }
                    painter.rect(
                        rect,
                        6,
                        if chosen { selected_fill } else { fill },
                        Stroke::new(
                            1.,
                            if chosen || response.hovered() {
                                accent
                            } else {
                                border
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    painter.with_clip_rect(rect.shrink(2.)).text(
                        center,
                        Align2::CENTER_CENTER,
                        p.name.chars().take(12).collect::<String>(),
                        FontId::proportional(11.),
                        ink,
                    );
                    if test_match.and_then(|issue| issue.passage.as_deref())
                        == Some(p.name.as_str())
                    {
                        painter.circle_filled(rect.right_top() + vec2(-2., 2.), 4., marker);
                    }
                    if p.name == self.start {
                        painter.circle_filled(rect.left_center() + vec2(5., 0.), 2.5, accent);
                        response.on_hover_text(format!("Start · {}", p.name));
                    } else {
                        response.on_hover_text(&p.name);
                    }
                }
            });
        let p = &passages[selected];
        if let Some(index) = self.indices.get(&p.name) {
            let routes = &self.nodes[*index].routes;
            let noun = if routes.len() == 1 {
                "choice"
            } else {
                "choices"
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} · {} {noun}", p.name, routes.len()));
                if p.name == self.start {
                    ui.colored_label(accent, "Start");
                }
            });
            egui::ScrollArea::vertical()
                .id_salt(("routes", &p.id))
                .max_height(154.)
                .show(ui, |ui| {
                    for (idx, route) in routes.iter().enumerate() {
                        ui.push_id(idx, |ui| {
                            if ui
                                .link(format!("{} → {}", route.label, route.target))
                                .clicked()
                                && let Some(target) = self.indices.get(&route.target)
                            {
                                next = self.nodes[*target].index;
                            }
                            for guard in &route.conditions {
                                ui.weak(format!("If {guard}"));
                            }
                            if !route.effects.is_empty() {
                                ui.weak(format!("On click · {}", route.effects.join(", ")));
                            }
                        });
                    }
                });
        } else {
            ui.weak(if p.is_stylesheet() {
                "Story stylesheet"
            } else if p.is_script() {
                "Story script"
            } else {
                "Starting values · Edit passage to change the initial story state."
            });
        }
        draft.selected = next;
    }
}

pub(super) fn references(source: &TwineSource) -> Result<Vec<Issue>> {
    let names = source
        .passages()
        .iter()
        .map(|p| p.name.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    Ok(source
        .harlowe_references()?
        .into_iter()
        .map(|r| {
            let message = match r.target {
                Some(target) if !names.contains(target.as_str()) => {
                    format!("Missing target · {target}")
                }
                Some(target) if r.conditional => {
                    format!("Hook · conditional or deferred · {target}")
                }
                Some(target) => format!("Literal target · {target}"),
                None => "Computed or uncertain · inspect source".to_owned(),
            };
            Issue {
                passage: Some(r.passage.into()),
                line: Some(r.line),
                span: Some(r.span),
                choice: Some(r.construct),
                message,
            }
        })
        .collect())
}
