//! Project-owned graph state. Only the visible view submits rendering work.
mod arrange;
mod paint;
mod subscriptions;
use crate::{
    files::Files,
    viewport::{Scene, Viewport},
};
use egui::{Key, Rect, Vec2, vec2};
use qt_runtime::{
    Runtime,
    workspace_graph::{Domain, Graph},
};
use std::sync::{Arc, Weak};
pub use subscriptions::Sources;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn summary(graph: &Graph) -> String {
    let nodes = graph.nodes.len();
    let links = graph.edges.len();
    format!(
        "{nodes} {} · {links} {}{}",
        if nodes == 1 { "node" } else { "nodes" },
        if links == 1 { "link" } else { "links" },
        if graph.truncated { " · partial" } else { "" }
    )
}

#[derive(Default, Serialize, Deserialize)]
pub struct GraphView {
    #[serde(skip)]
    pub focus: bool,
    story_active: bool,
    calls: View,
    story: View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceRevision {
    Index(usize),
    Notebook(Option<qt_core::documents::Revision>),
}

#[derive(Default, Serialize, Deserialize)]
struct View {
    selected_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned_id: Option<String>,
    #[serde(skip)]
    last_snapshot: Weak<Graph>,
    #[serde(skip)]
    layout: Option<Layout>,
    #[serde(skip)]
    selected: Option<usize>,
    /// Positions live with the view rather than the graph source. Node IDs are
    /// stable across refreshes (and unlike indexes, survive a reordered graph).
    #[serde(default)]
    positions: BTreeMap<String, Vec2>,
    #[serde(skip)]
    placement_revision: u64,
    #[serde(skip)]
    selected_nodes: BTreeSet<String>,
    #[serde(skip)]
    drag: Option<Drag>,
    #[serde(skip)]
    undo_layout: Option<(BTreeMap<String, Vec2>, Pose)>,
    pose: Pose,
}

struct Drag {
    origin: egui::Pos2,
    offset: Vec2,
    nodes: Vec<(usize, Vec2)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Pose {
    offset: Vec2,
    // Logarithmic zoom relative to the fitted graph.
    zoom: f32,
}

impl GraphView {
    /// The placement map only changes on direct manipulation, undo or
    /// reconciliation. Avoid copying every node position on idle frames.
    pub(crate) fn stamp(&self) -> impl PartialEq + use<> {
        (
            self.story_active,
            [&self.calls, &self.story].map(|view| {
                (
                    view.selected_id.clone(),
                    view.pinned_id.clone(),
                    view.pose.offset,
                    view.pose.zoom,
                    view.placement_revision,
                )
            }),
        )
    }

    /// Resolve stable IDs in this view's current publication. Persist only
    /// the ID, never cached labels, private relationships or node indices.
    pub(crate) fn inspect(
        &mut self,
        ui: &mut egui::Ui,
        sources: &mut Sources,
        runtime: &Runtime,
        files: &Files,
        fixed: Option<Domain>,
    ) {
        if let Some(domain) = fixed {
            self.story_active = domain == Domain::Story;
        }
        let domain = if self.story_active {
            Domain::Story
        } else {
            Domain::Calls
        };
        let source = sources.observe(runtime, files, domain);
        if let Some(error) = &source.error {
            ui.weak(error);
            return;
        }
        let Some(graph) = source.current() else {
            ui.weak("Waiting for the graph…");
            return;
        };
        let view = if self.story_active {
            &mut self.story
        } else {
            &mut self.calls
        };
        if view.pinned_id.is_some() {
            if ui.button("Unpin node").clicked() {
                view.pinned_id = None;
            }
        } else if view
            .selected_id
            .as_ref()
            .is_some_and(|id| graph.nodes.iter().any(|n| &n.id == id))
            && ui.button("Pin node").clicked()
        {
            view.pinned_id.clone_from(&view.selected_id);
        }
        let Some(id) = view.pinned_id.as_ref().or(view.selected_id.as_ref()) else {
            ui.weak("Select a node to see its connections.");
            return;
        };
        let Some((index, node)) = graph
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| &node.id == id)
        else {
            ui.weak("This node is no longer in the current graph.");
            return;
        };
        if view.pinned_id.is_some() {
            ui.strong(format!("Pinned · {}", node.label));
        } else {
            ui.strong(&node.label);
        }
        ui.weak(&node.kind);
        for edge in graph
            .edges
            .iter()
            .filter(|edge| edge.from == index || edge.to == index)
        {
            ui.label(format!(
                "{} {} {}",
                graph.nodes[edge.from].label, edge.label, graph.nodes[edge.to].label
            ));
        }
    }

    pub fn select_domain(&mut self, story: bool) {
        self.story_active = story;
    }
    pub fn new(writing: bool) -> Self {
        Self {
            focus: false,
            story_active: writing,
            calls: View::default(),
            story: View::default(),
        }
    }

    pub fn ui(
        &mut self,
        (instance, fixed): (&str, Option<Domain>),
        sources: &mut Sources,
        ui: &mut egui::Ui,
        runtime: &Runtime,
        files: &mut Files,
        viewport: &mut Viewport,
    ) {
        if let Some(domain) = fixed {
            self.story_active = domain == Domain::Story;
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.story_active, false, "Code calls");
                ui.selectable_value(&mut self.story_active, true, "Story relationships");
            });
        }
        let domain = if self.story_active {
            Domain::Story
        } else {
            Domain::Calls
        };
        let view = match domain {
            Domain::Calls => &mut self.calls,
            Domain::Story => &mut self.story,
        };
        let source = sources.observe(runtime, files, domain);
        if let Some(error) = &source.error {
            ui.label(error);
            if ui.button("Retry").clicked() {
                source.refresh = true;
            }
            return;
        }
        let Some(graph) = &source.graph else {
            ui.spinner();
            return;
        };
        view.reconcile(graph);
        if graph.nodes.is_empty() {
            ui.label(match domain {
                Domain::Calls => "No indexed functions yet. Run the project index.",
                Domain::Story => "Add characters or places to your story notebook, then refresh.",
            });
            if ui.button("Refresh").clicked() {
                source.refresh = true;
            }
            return;
        }
        let mut refresh = false;
        let mut open = false;
        let mut center = false;
        let mut fit = false;
        ui.horizontal_wrapped(|ui| {
            ui.weak(summary(graph));
            refresh = ui.button("Refresh").clicked();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                view.pose.scale(-0.25, Vec2::ZERO);
            }
            if ui.button("+").on_hover_text("Zoom in").clicked() {
                view.pose.scale(0.25, Vec2::ZERO);
            }
            fit = ui.button("Fit").clicked();
            if ui
                .button("Auto-arrange")
                .on_hover_text("Arrange by relationship, from left to right")
                .clicked()
            {
                view.placement_revision = view.placement_revision.wrapping_add(1);
                view.layout = None;
                view.undo_layout = Some((
                    std::mem::take(&mut view.positions),
                    std::mem::take(&mut view.pose),
                ));
            }
            if view.undo_layout.is_some()
                && ui.button("Undo layout").clicked()
                && let Some((positions, pose)) = view.undo_layout.take()
            {
                view.placement_revision = view.placement_revision.wrapping_add(1);
                view.layout = None;
                view.positions = positions;
                view.pose = pose;
            }
            let label = view
                .selected
                .map(|i| graph.nodes[i].label.as_str())
                .unwrap_or("Select node");
            egui::ComboBox::from_id_salt("graph-nodes")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (i, node) in graph.nodes.iter().enumerate() {
                        if ui
                            .selectable_value(&mut view.selected, Some(i), &node.label)
                            .clicked()
                        {
                            view.selected_nodes.clear();
                            view.selected_nodes.insert(node.id.clone());
                            center = true;
                        }
                    }
                });
            if let Some(i) = view.selected
                && graph.nodes[i].path.is_some()
            {
                open = ui.button("Open source").clicked();
            }
        });
        if refresh {
            source.refresh = true;
            return;
        }
        if let Some(i) = view.selected {
            let selected = &graph.nodes[i];
            let links = graph
                .edges
                .iter()
                .filter(|e| e.from == i || e.to == i)
                .map(|e| {
                    format!(
                        "{} {} {}",
                        graph.nodes[e.from].label, e.label, graph.nodes[e.to].label
                    )
                })
                .collect::<Vec<_>>();
            ui.add(
                egui::Label::new(if links.is_empty() {
                    selected
                        .path
                        .as_ref()
                        .map_or_else(|| selected.label.clone(), |path| path.display().to_string())
                } else {
                    links.join("    ·    ")
                })
                .truncate(),
            )
            .on_hover_text(links.join("\n"));
        } else {
            ui.weak("Drag to move  ·  Shift-click to select multiple cards");
        }
        view.selected_id = view.selected.map(|i| graph.nodes[i].id.clone());
        let size = ui.available_size();
        if size.min_elem() < 12. {
            return;
        }
        let (_, rect) = ui.allocate_space(size);
        let owner = egui::Id::new((runtime.engine().cwd(), instance, domain == Domain::Story));
        let response = ui.interact(rect, owner.with("canvas"), egui::Sense::click_and_drag());
        // Camera movement only transforms the world-space points. A drag
        // updates those points together with the persisted positions below.
        let layout = Layout::cached(&mut view.layout, graph, size, &view.positions);
        if std::mem::take(&mut self.focus) || response.clicked() || response.drag_started() {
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
                let mut pressed = |key| input.consume_key(egui::Modifiers::NONE, key);
                let n = graph.nodes.len();
                if pressed(Key::ArrowRight) || pressed(Key::ArrowDown) {
                    view.selected = Some(view.selected.map_or(0, |i| (i + 1) % n));
                    center = true;
                } else if pressed(Key::ArrowLeft) || pressed(Key::ArrowUp) {
                    view.selected = Some(view.selected.map_or(n - 1, |i| (i + n - 1) % n));
                    center = true;
                }
                if center && let Some(i) = view.selected {
                    view.selected_nodes.clear();
                    view.selected_nodes.insert(graph.nodes[i].id.clone());
                }
                if pressed(Key::Home) {
                    fit = true;
                }
                open |= pressed(Key::Enter);
            });
        }
        if fit {
            let bounds = layout.bounds();
            let scale = layout.fit_scale(bounds);
            view.pose.zoom = (scale / layout.fit).ln().clamp(-1.5, 3.);
            view.pose.offset = -bounds.center().to_vec2() * layout.scale(&view.pose);
        }
        if center && let Some(index) = view.selected {
            view.pose.zoom = view.pose.zoom.max((0.8 / layout.fit).ln().min(3.));
            view.pose.offset = -layout.point(index) * layout.scale(&view.pose);
        }
        if response.hovered()
            && let Some(pointer) = response.hover_pos()
        {
            let delta = ui.input(|i| i.smooth_scroll_delta().y);
            if delta.abs() > 0.001 {
                viewport.request_rate(120);
            }
            view.pose.scale(delta * 0.004, pointer - rect.center());
        }
        let mut boxes: Vec<_> = (0..graph.nodes.len())
            .map(|i| layout.node(i, &view.pose))
            .collect();
        let hit = response.hover_pos().and_then(|p| {
            boxes
                .iter()
                .rposition(|r| r.contains(p - rect.min.to_vec2()))
        });
        let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if response.dragged() {
            viewport.request_rate(120);
        }
        if response.drag_started()
            && let Some(press) = ui.input(|i| i.pointer.press_origin())
        {
            let origin = boxes
                .iter()
                .rposition(|r| r.contains(press - rect.min.to_vec2()));
            let mut nodes = Vec::new();
            if let Some(i) = origin {
                let id = graph.nodes[i].id.clone();
                // Dragging any already-selected card moves the whole group.
                // A fresh card replaces the group unless Command/Ctrl is held.
                if !additive && !view.selected_nodes.contains(&id) {
                    view.selected_nodes.clear();
                }
                view.selected_nodes.insert(id.clone());
                view.selected = Some(i);
                // Freeze the grid when manual placement starts so resizing a dock
                // cannot move a neighbouring card underneath the dragged group.
                view.placement_revision = view.placement_revision.wrapping_add(1);
                for (node, point) in graph.nodes.iter().zip(&layout.points) {
                    view.positions.insert(node.id.clone(), *point);
                }
                for (index, node) in graph.nodes.iter().enumerate() {
                    if view.selected_nodes.contains(&node.id) {
                        nodes.push((index, layout.point(index)));
                    }
                }
            }
            view.drag = Some(Drag {
                origin: press,
                offset: view.pose.offset,
                nodes,
            });
        }
        // Measuring from the press includes the motion before egui crossed
        // its drag threshold and the last motion bundled with button-up.
        if (response.dragged() || response.drag_stopped())
            && let Some(drag) = &view.drag
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
        {
            let delta = pointer - drag.origin;
            if drag.nodes.is_empty() {
                view.pose.offset = drag.offset + delta;
            } else {
                view.placement_revision = view.placement_revision.wrapping_add(1);
                let step = delta / layout.scale(&view.pose);
                for &(index, start) in &drag.nodes {
                    let point = start + step;
                    layout.points[index] = point;
                    if let Some(pos) = view.positions.get_mut(&graph.nodes[index].id) {
                        *pos = point;
                    }
                }
            }
            for (index, bounds) in boxes.iter_mut().enumerate() {
                *bounds = layout.node(index, &view.pose);
            }
        }
        if response.drag_stopped() {
            view.drag = None;
        }
        if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(i) = hit {
                let id = graph.nodes[i].id.clone();
                if additive && !view.selected_nodes.remove(&id) {
                    view.selected_nodes.insert(id);
                } else if !additive {
                    view.selected_nodes.clear();
                    view.selected_nodes.insert(id);
                }
                view.selected = if view.selected_nodes.contains(&graph.nodes[i].id) {
                    Some(i)
                } else {
                    view.selected_nodes
                        .iter()
                        .find_map(|id| graph.nodes.iter().position(|node| &node.id == id))
                };
            } else if !additive {
                view.selected = None;
                view.selected_nodes.clear();
            }
        }
        if response.double_clicked() && hit.is_some() {
            open = true;
        }
        if open
            && let Some(i) = view.selected
            && let Some(path) = &graph.nodes[i].path
        {
            files.open_source(path.clone());
        }
        if let Some(i) = hit {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&graph.nodes[i].label);
        }
        view.selected_id = view.selected.map(|i| graph.nodes[i].id.clone());
        let canvas = paint::Canvas {
            graph,
            layout,
            boxes: &boxes,
            selected: &view.selected_nodes,
            pose: &view.pose,
        };
        canvas.render(ui, viewport, owner, rect);
    }
}
impl View {
    fn reconcile(&mut self, graph: &Arc<Graph>) {
        let snapshot = Arc::downgrade(graph);
        if self.last_snapshot.ptr_eq(&snapshot) {
            return;
        }
        self.last_snapshot = snapshot;
        self.layout = None;
        self.selected = self
            .selected_id
            .as_ref()
            .and_then(|id| graph.nodes.iter().position(|n| &n.id == id));
        self.selected_nodes
            .retain(|id| graph.nodes.iter().any(|n| &n.id == id));
        if self.selected_nodes.is_empty()
            && let Some(i) = self.selected
        {
            self.selected_nodes.insert(graph.nodes[i].id.clone());
        }
        let count = self.positions.len();
        self.positions
            .retain(|id, _| graph.nodes.iter().any(|n| &n.id == id));
        if count != self.positions.len() {
            self.placement_revision = self.placement_revision.wrapping_add(1);
        }
        self.pose.zoom = self.pose.zoom.clamp(-1.5, 3.);
        self.pose.offset = self.pose.offset.clamp(Vec2::splat(-1e6), Vec2::splat(1e6));
        self.undo_layout = None;
        self.drag = None;
    }
}
impl Pose {
    fn scale(&mut self, delta: f32, anchor: Vec2) {
        if delta == 0. {
            return;
        }
        let next = (self.zoom + delta).clamp(-1.5, 3.);
        self.offset = anchor + (self.offset - anchor) * (next - self.zoom).exp();
        self.zoom = next;
    }
}

// Card dimensions and port spacing follow ChooseIt3D's Story canvas.
// High fan-out symbols share the final port to keep cards navigable.
const CARD_WIDTH: f32 = 212.;
const MAX_ROWS: usize = 4;
struct Layout {
    size: Vec2,
    fit: f32,
    points: Vec<Vec2>,
    sizes: Vec<Vec2>,
    outputs: Vec<Vec<usize>>,
}
impl Layout {
    fn cached<'a>(
        cache: &'a mut Option<Self>,
        graph: &Graph,
        size: Vec2,
        positions: &BTreeMap<String, Vec2>,
    ) -> &'a mut Self {
        if cache.as_ref().is_some_and(|layout| layout.size != size) {
            *cache = None;
        }
        cache.get_or_insert_with(|| Self::new(graph, size, positions))
    }

    fn new(graph: &Graph, size: Vec2, positions: &BTreeMap<String, Vec2>) -> Self {
        let mut outputs = vec![vec![]; graph.nodes.len()];
        for (i, e) in graph.edges.iter().enumerate() {
            outputs[e.from].push(i);
        }
        let sizes: Vec<_> = outputs
            .iter()
            .map(|rows| vec2(CARD_WIDTH, 63. + 23. * rows.len().clamp(1, MAX_ROWS) as f32))
            .collect();
        let points = arrange::diagram_layout(graph, &sizes, &BTreeMap::new());
        let mut layout = Self {
            size,
            fit: 1.,
            points,
            sizes,
            outputs,
        };
        // Base scale depends only on the graph and panel. Dragging one card
        // must never change the scale under the pointer.
        layout.fit = layout.fit_scale(layout.bounds());
        if !positions.is_empty() {
            layout.points = arrange::diagram_layout(graph, &layout.sizes, positions);
        }
        layout
    }
    fn bounds(&self) -> Rect {
        self.points
            .iter()
            .zip(&self.sizes)
            .fold(Rect::NOTHING, |r, (p, s)| {
                r.union(Rect::from_center_size(p.to_pos2(), *s))
            })
    }
    fn fit_scale(&self, bounds: Rect) -> f32 {
        ((self.size.x - 48.) / bounds.width())
            .min((self.size.y - 70.) / bounds.height())
            .clamp(0.04, 1.2)
    }
    fn point(&self, i: usize) -> Vec2 {
        self.points[i]
    }
    fn scale(&self, pose: &Pose) -> f32 {
        self.fit * pose.zoom.exp()
    }
    fn node(&self, i: usize, pose: &Pose) -> Rect {
        let scale = self.scale(pose);
        Rect::from_center_size(
            self.size.to_pos2() * 0.5 + pose.offset + self.point(i) * scale,
            self.sizes[i] * scale,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persisted_graph_keeps_identity_and_camera_without_runtime_payloads() {
        let mut graph = GraphView::new(true);
        graph.story.pose.zoom = 1.;
        graph.story.selected_id = Some("character-j".into());
        graph.story.selected = Some(8);

        graph.calls.pose.offset = vec2(11., 14.);
        graph
            .story
            .positions
            .insert("character-j".into(), vec2(40., 8.));
        let mut legacy = serde_json::to_value(&graph).unwrap();
        legacy["calls"].as_object_mut().unwrap().remove("positions");
        legacy["story"].as_object_mut().unwrap().remove("positions");
        let restored: GraphView = serde_json::from_value(legacy).unwrap();
        assert!(restored.story_active);
        assert_eq!(restored.story.selected_id.as_deref(), Some("character-j"));
        assert_eq!(restored.story.pose.zoom, 1.);
        assert_eq!(restored.calls.pose.offset, vec2(11., 14.));
        assert!(restored.calls.positions.is_empty() && restored.story.positions.is_empty());
        assert!(
            restored.story.selected.is_none() && restored.story.last_snapshot.upgrade().is_none()
        );
    }
}
