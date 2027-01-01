//! Project-local dock instances. Only the small, versioned view state survives
//! hiding a tab. Project documents and background jobs have separate owners.
mod asset;
mod reference;
pub(crate) use reference::Reference;
mod spatial;
use crate::{files::Files, graph::GraphView, layouts::Pane};
use egui::{Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Graph,
    Asset,
    Timeline,
    Canvas,
    Reference,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Graph, Self::Timeline, Self::Canvas, Self::Reference];
    pub fn title(self) -> &'static str {
        match self {
            Self::Asset => "3D preview",
            Self::Graph => "Graph",
            Self::Reference => "Reference",
            Self::Timeline => "Timeline",
            Self::Canvas => "Canvas",
        }
    }
    pub fn key(self, index: u32) -> String {
        if index == 1 {
            self.title().into()
        } else {
            format!("qt.{}.{index}", self.title())
        }
    }
    pub fn parse(key: &str) -> Option<Pane> {
        for kind in Self::ALL {
            if key == kind.title() {
                return Some(Pane::View(kind, 1));
            }
            if let Some((_, number)) = key.rsplit_once('.')
                && let Ok(index @ 2..=64) = number.parse::<u32>()
                && key == kind.key(index)
            {
                return Some(Pane::View(kind, index));
            }
        }
        None
    }
}

/// Keep ScrollArea's virtual row stride in sync with the visible button,
/// including theme padding at different font sizes.
pub(crate) fn scene_row_height(ui: &egui::Ui) -> f32 {
    (ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y)
        .ceil()
        .max(ui.spacing().interact_size.y)
}

type Instance = String;
pub type Saved = BTreeMap<String, serde_json::Value>;
#[derive(Default)]
pub struct Views {
    live: HashMap<Instance, Model>,
    graphs: crate::graph::Sources,
    changed: HashSet<Instance>,
    visible: HashSet<Instance>,
    pub focus_graph: bool,
    pub graph_story: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "model", content = "state")]
pub enum Model {
    Graph(Box<GraphView>),
    Asset(Box<asset::Preview>),
    Scenes(Scenes),
    Reference(reference::Reference),
    #[serde(skip)]
    Unavailable,
}

impl Views {
    pub(crate) fn listen(&mut self, wake: &std::task::Waker) {
        self.graphs.listen(wake);
    }

    pub fn begin(&mut self) {
        self.visible.clear();
        self.graphs.begin();
    }
    pub fn finish(&mut self, saved: &mut Saved) {
        // All tabs read the same prior snapshot. Publish each changed
        // instance at most once, after docking and input have settled.
        for key in self.changed.drain() {
            if let Some(model) = self.live.get_mut(&key) {
                model.publish(key, saved);
            }
        }
        self.graphs.finish();
        self.live.retain(|id, _| self.visible.contains(id));
    }
    pub fn show(
        &mut self,
        id: (Kind, u32),
        saved: &Saved,
        writing: bool,
        draw: impl FnOnce(&mut Model, &mut crate::graph::Sources),
    ) {
        self.show_named(id.0.key(id.1), id.0, saved, writing, draw);
    }

    pub fn show_named(
        &mut self,
        key: String,
        kind: Kind,
        saved: &Saved,
        writing: bool,
        draw: impl FnOnce(&mut Model, &mut crate::graph::Sources),
    ) {
        self.visible.insert(key.clone());
        let model = self.live.entry(key.clone()).or_insert_with(|| {
            if let Some(value) = saved.get(&key) {
                if value["version"] == 1
                    && let Ok(model) = serde_json::from_value(value["data"].clone())
                    && matches!(
                        (kind, &model),
                        (Kind::Asset, Model::Asset(_))
                            | (Kind::Graph, Model::Graph(_))
                            | (Kind::Reference, Model::Reference(_))
                            | (Kind::Timeline | Kind::Canvas, Model::Scenes(_))
                    )
                {
                    return model;
                }
                return Model::Unavailable;
            }
            match kind {
                Kind::Asset => Model::Asset(Default::default()),
                Kind::Graph => Model::Graph(Box::new(GraphView::new(writing))),
                Kind::Reference => Model::Reference(Default::default()),
                Kind::Timeline | Kind::Canvas => Model::Scenes(Scenes::default()),
            }
        });
        if key == "Graph"
            && let Model::Graph(graph) = model
        {
            graph.focus |= std::mem::take(&mut self.focus_graph);
            if let Some(story) = self.graph_story.take() {
                graph.select_domain(story);
                self.changed.insert(key.clone());
            }
        }
        let changed = match model {
            Model::Graph(graph) => {
                let before = graph.stamp();
                draw(model, &mut self.graphs);
                matches!(model, Model::Graph(graph) if graph.stamp() != before)
            }
            Model::Scenes(state) => {
                let before = state.stamp();
                draw(model, &mut self.graphs);
                matches!(model, Model::Scenes(state) if state.stamp() != before || state.moved.is_some())
            }
            Model::Asset(state) => {
                let before = state.pose.clone();
                draw(model, &mut self.graphs);
                matches!(model, Model::Asset(state) if state.pose != before)
            }
            Model::Reference(state) => {
                let before = state.clone();
                draw(model, &mut self.graphs);
                matches!(model, Model::Reference(state) if *state != before)
            }
            Model::Unavailable => {
                draw(model, &mut self.graphs);
                return;
            }
        };
        if changed || !saved.contains_key(&key) {
            self.changed.insert(key);
        }
    }
}

impl Model {
    fn publish(&mut self, key: Instance, saved: &mut Saved) {
        if let Model::Scenes(state) = self
            && let Some(snapshot) = saved.get_mut(&key)
            && let Some(fields) = snapshot
                .pointer_mut("/data/state")
                .and_then(serde_json::Value::as_object_mut)
            && let Some(positions) = fields
                .get_mut("positions")
                .and_then(serde_json::Value::as_object_mut)
        {
            // Only one pointer owns a drag. Patch that one card, leaving
            // unrelated positions intact even during a long gesture.
            if let Some(id) = state.moved.take()
                && let Some(pos) = state.positions.get(&id)
            {
                positions.insert(id, serde_json::json!(pos));
            }
            fields.insert("selected".into(), serde_json::json!(state.selected));
            fields.insert("pinned".into(), serde_json::json!(state.pinned));
            fields.insert("offset".into(), serde_json::json!(state.offset));
            fields.insert("zoom".into(), serde_json::json!(state.zoom));
            return;
        }
        if let Model::Scenes(state) = self {
            state.moved = None;
        }
        if !matches!(self, Model::Unavailable)
            && let Ok(data) = serde_json::to_value(self)
        {
            saved.insert(key, serde_json::json!({"version":1, "data":data}));
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Scenes {
    selected: Option<String>,
    #[serde(default)]
    pinned: Option<String>,
    offset: Vec2,
    zoom: f32,
    positions: BTreeMap<String, Vec2>,
    #[serde(skip)]
    spatial: Box<spatial::Cache>,
    #[serde(skip)]
    moved: Option<String>,
}

impl Scenes {
    fn stamp(&self) -> (Option<String>, Option<String>, Vec2, f32) {
        (
            self.selected.clone(),
            self.pinned.clone(),
            self.offset,
            self.zoom,
        )
    }

    pub(crate) fn inspect(
        &mut self,
        kind: Kind,
        ui: &mut egui::Ui,
        files: &Files,
    ) -> Option<qt_novel::Scene> {
        let (_, book) = files.manuscript()?;
        let Some(index) = self.spatial.get(kind, &book, &self.positions) else {
            ui.spinner();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            return None;
        };
        if self.pinned.is_some() {
            if ui.button("Unpin scene").clicked() {
                self.pinned = None;
            }
        } else if self
            .selected
            .as_ref()
            .is_some_and(|id| index.by_id.contains_key(id))
            && ui.button("Pin scene").clicked()
        {
            self.pinned.clone_from(&self.selected);
        }
        let Some(id) = self.pinned.as_ref().or(self.selected.as_ref()) else {
            ui.weak("Select a scene to see its people and story notes.");
            return None;
        };
        let Some(&row) = index.by_id.get(id) else {
            ui.weak("This scene is no longer in the manuscript.");
            return None;
        };
        if self.pinned.is_some() {
            ui.weak("Pinned scene");
        }
        book.scenes.get(row).cloned()
    }

    fn cards(
        positions: &BTreeMap<String, Vec2>,
        kind: Kind,
        scenes: &[qt_novel::Scene],
    ) -> Vec<Vec2> {
        let mut tracks = BTreeMap::new();
        let first = scenes.iter().map(|s| s.day).min().unwrap_or_default();
        let mut slots = BTreeMap::new();
        let mut lanes = Vec::new();
        for scene in scenes {
            let next = tracks.len();
            let lane = *tracks.entry(&scene.chapter).or_insert(next);
            let day = if kind == Kind::Timeline {
                i64::from(scene.day) - i64::from(first)
            } else {
                0
            };
            let row = slots.entry((lane, day)).or_insert(0);
            lanes.push((lane, day, *row));
            *row += 1;
        }
        let mut heights = vec![1; tracks.len()];
        for &(lane, _, row) in &lanes {
            heights[lane] = heights[lane].max(row + 1);
        }
        let mut top = 0;
        for h in &mut heights {
            let height = *h;
            *h = top;
            top += height;
        }
        scenes
            .iter()
            .zip(lanes)
            .map(|(s, (lane, day, row))| {
                if kind == Kind::Canvas {
                    positions
                        .get(&s.id)
                        .copied()
                        .unwrap_or(vec2(lane as f32 * 200., row as f32 * 86.))
                } else {
                    vec2(day as f32 * 200., (heights[lane] + row) as f32 * 86.)
                }
            })
            .collect()
    }

    pub fn ui(&mut self, kind: Kind, ui: &mut egui::Ui, files: &mut Files) {
        let Some((_, book)) = files.manuscript().filter(|(_, b)| !b.scenes.is_empty()) else {
            ui.strong(if kind == Kind::Timeline {
                "Story timeline"
            } else {
                "Scene board"
            });
            ui.label("Open a draft and add it to the manuscript to see its scene here.");
            files.scene_action(ui);
            return;
        };
        let scenes = &book.scenes;
        let timeline = kind == Kind::Timeline;
        let Some(index) = self.spatial.get(kind, &book, &self.positions) else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Arranging scenes…");
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            return;
        };
        let mut active = self
            .selected
            .as_ref()
            .and_then(|id| index.by_id.get(id))
            .copied();
        let mut center = false;
        let mut open = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button("−").clicked() {
                self.zoom -= 0.2;
            }
            if ui.button("+").clicked() {
                self.zoom += 0.2;
            }
            if ui.button("Home").clicked() {
                self.zoom = 0.;
                self.offset = Vec2::ZERO;
            }
            let label = active.map_or("Select scene", |i| scenes[i].title.as_str());
            let picker = ui.add(egui::Button::new(format!("{label}  ▾")).truncate());
            egui::Popup::menu(&picker).width(260.).show(|ui| {
                ui.set_min_width(235.);
                let height = scene_row_height(ui);
                egui::ScrollArea::vertical().max_height(290.).show_rows(
                    ui,
                    height,
                    scenes.len(),
                    |ui, range| {
                        for i in range {
                            let choice =
                                egui::Button::selectable(active == Some(i), &scenes[i].title)
                                    .truncate();
                            if ui
                                .add_sized([ui.available_width(), height], choice)
                                .clicked()
                            {
                                active = Some(i);
                                center = true;
                                ui.close();
                            }
                        }
                    },
                );
            });
            if active.is_some() {
                open = ui.button("Open source").clicked();
            }
        });
        ui.weak(if timeline {
            "Story days →   ·   Chapters ↓"
        } else {
            "Drag cards to arrange   ·   Double-click to open"
        });
        let size = ui.available_size();
        if size.min_elem() < 12. {
            return;
        }
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let origin = rect.min + Vec2::splat(10.);

        self.zoom = self.zoom.clamp(-1.5, 1.);
        if response.hovered()
            && let Some(pointer) = response.hover_pos()
        {
            let old = self.zoom;
            self.zoom = (old + ui.input(|i| i.smooth_scroll_delta().y) * 0.004).clamp(-1.5, 1.);
            self.offset += (pointer - origin - self.offset) * (1. - (self.zoom - old).exp());
        }
        let scale = self.zoom.exp();
        if center || response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|input| {
                let mut key = |k| input.consume_key(egui::Modifiers::NONE, k);
                let n = scenes.len();
                if key(egui::Key::ArrowRight) || key(egui::Key::ArrowDown) {
                    active = Some(active.map_or(0, |i| (i + 1) % n));
                    center = true;
                }
                if key(egui::Key::ArrowLeft) || key(egui::Key::ArrowUp) {
                    active = Some(active.map_or(n - 1, |i| (i + n - 1) % n));
                    center = true;
                }
                open |= key(egui::Key::Enter);
            });
        }
        let card = spatial::CARD;
        if center && let Some(i) = active {
            self.offset = rect.center() - origin - (index.points[i] + card * 0.5) * scale;
        }
        self.offset += response.drag_delta();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 9., ui.visuals().extreme_bg_color);
        let world = egui::Rect::from_min_max(
            ((rect.min - origin - self.offset) / scale).to_pos2(),
            ((rect.max - origin - self.offset) / scale).to_pos2(),
        );
        let mut visible = index.visible(world);
        // A manually placed card can cover another one. Keep the active
        // card on top while dragging so its label and outline stay visible.
        if !timeline
            && let Some(i) = active
            && let Ok(at) = visible.binary_search(&i)
        {
            visible.remove(at);
            visible.push(i);
        }
        for i in visible {
            let s = &scenes[i];
            let point = index.points[i];
            let bounds =
                egui::Rect::from_min_size(origin + self.offset + point * scale, card * scale);
            if !bounds.intersects(rect) {
                continue;
            }
            let hit = ui.interact(
                bounds.intersect(rect),
                response.id.with(&s.id),
                if timeline {
                    egui::Sense::click()
                } else {
                    egui::Sense::click_and_drag()
                },
            );
            if hit.clicked() || hit.drag_started() {
                active = Some(i);
                response.request_focus();
            }
            if hit.double_clicked() {
                active = Some(i);
                open = true;
            }
            if !timeline && (hit.dragged() || hit.drag_stopped()) {
                let next = if hit.drag_stopped() {
                    (point / 8.).round() * 8.
                } else {
                    point + hit.drag_delta() / scale
                };
                self.positions.insert(s.id.clone(), next);
                self.moved = Some(s.id.clone());
                index.move_to(i, next);
            }
            let selected = active == Some(i);
            let style = ui.visuals();
            let accent = style.hyperlink_color;
            let (fill, stroke) = if selected {
                (style.selection.bg_fill, egui::Stroke::new(1.5, accent))
            } else if hit.hovered() {
                (
                    style.widgets.hovered.weak_bg_fill,
                    egui::Stroke::new(1., accent),
                )
            } else {
                (
                    style.widgets.inactive.weak_bg_fill,
                    style.widgets.noninteractive.bg_stroke,
                )
            };
            painter.rect(
                bounds,
                (10. * scale).clamp(3., 14.),
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
            let text = painter.with_clip_rect(bounds.shrink(3. * scale).intersect(rect));
            let label = |value: &str, y: f32, size: f32, color: egui::Color32| {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    value.to_owned(),
                    egui::FontId::proportional(size * scale),
                    color,
                );
                job.wrap.max_width = bounds.width() - 24. * scale;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let galley = text.layout_job(job);
                text.galley(bounds.min + vec2(12., y) * scale, galley, color);
            };
            if scale >= 0.52 {
                let day = if s.chapter.is_empty() {
                    format!("Day {}", s.day)
                } else {
                    format!("{}  ·  Day {}", s.chapter, s.day)
                };
                label(&day, 7., 12., accent);
                label(&s.title, 25., 16., style.text_color());
                label(&s.pov, 48., 12., style.weak_text_color());
            } else {
                label(&s.title, 21., 23., style.text_color());
            }
            hit.on_hover_text(&s.title);
        }
        self.selected = active.map(|i| scenes[i].id.clone());
        if open && let Some(i) = active {
            files.open_source(scenes[i].path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_instances_restore_independently_and_future_state_is_opaque() {
        let mut views = Views::default();
        let mut saved = Saved::new();
        for i in [1, 2] {
            views.show((Kind::Canvas, i), &saved, false, |model, _| {
                let Model::Scenes(state) = model else {
                    panic!()
                };
                state.selected = Some(format!("scene-{i}"));
                state.offset.x = i as f32 * 12.;
            });
        }
        assert!(saved.is_empty());
        views.finish(&mut saved);
        assert_eq!(saved.len(), 2);
        views.begin();
        views.finish(&mut saved);
        assert!(views.live.is_empty());
        let mut saved: Saved =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        saved.get_mut("Canvas").unwrap()["version"] = serde_json::json!(3);
        let future = saved["Canvas"].clone();
        views.show((Kind::Canvas, 1), &saved, true, |m, _| {
            assert!(matches!(m, Model::Unavailable))
        });
        assert_eq!(saved["Canvas"], future);
        views.show((Kind::Canvas, 2), &saved, true, |model, _| {
            let Model::Scenes(state) = model else {
                panic!()
            };
            assert_eq!(state.selected.as_deref(), Some("scene-2"));
            assert_eq!(state.offset.x, 24.);
        });
    }

    #[test]
    fn overlapping_story_days_stack_inside_chapter_lanes() {
        let scenes =
            [("a", 2), ("b", 1), ("a", 2), ("a", 1)].map(|(chapter, day)| qt_novel::Scene {
                chapter: chapter.into(),
                day,
                ..Default::default()
            });
        let points = Scenes::cards(&BTreeMap::new(), Kind::Timeline, &scenes);
        assert_eq!(points[0].x, points[2].x);
        assert!(points[0].x > points[1].x);
        assert!(points[0].y < points[2].y && points[2].y < points[1].y);
        assert_eq!(points[0].y, points[3].y);
    }
}
