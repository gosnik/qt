use super::*;
use crate::viewport::Scene;
use activity::{ActivityItem, ActivityProjection, ActivityStatus};
use egui::{Align2, FontId, Sense, Stroke, StrokeKind};
use std::collections::{HashMap, HashSet};

const REGION_SIZE: Vec2 = vec2(338., 232.);
const REGION: f32 = 1.42;
const CELL: Vec2 = vec2(364., 254.);
struct Site<'a> {
    project: &'a Project,
    key: String,
    position: Vec2,
    work: Option<&'a Workspace>,
    items: Vec<&'a ActivityItem>,
}
fn capacity_label(site: &Site<'_>) -> String {
    let Some(work) = site.work.filter(|w| !w.runtime.engine().is_ssh_project()) else {
        return format!("{} configured agents", site.project.subagents.len());
    };
    let state = work.runtime.subagents().budget().snapshot();
    let usage = match state.limit {
        None => format!("{} in use · default", state.used),
        Some(0) => format!("{} in use · on hold", state.used),
        Some(limit) => format!("{} of {limit} in use", state.used),
    };
    if state.waiting == 0 {
        usage
    } else {
        format!("{usage} · {} waiting", state.waiting)
    }
}

enum NodeAction<'a> {
    Capacity,
    Peek(&'a ActivityItem),
    Page(usize),
    Visit(Page),
    Info(String),
}
struct Node<'a> {
    key: String,
    label: String,
    action: NodeAction<'a>,
}

#[derive(Clone, Copy)]
enum Entry<'a> {
    Task(&'a ActivityItem),
    Thread(&'a str, &'a str),
    File(&'a std::path::Path),
}

const PAGE_SIZE: usize = 12;

/// Count the available items, constructing labels, paths and click targets
/// only for the page that will actually be painted.
struct DetailPage<T> {
    first: usize,
    total: usize,
    visible: Vec<T>,
}

impl<T> DetailPage<T> {
    fn new(page: usize) -> Self {
        Self {
            first: page * PAGE_SIZE,
            total: 0,
            visible: Vec::with_capacity(PAGE_SIZE),
        }
    }
    fn push(&mut self, build: impl FnOnce() -> T) {
        if self.total >= self.first && self.visible.len() < PAGE_SIZE {
            self.visible.push(build());
        }
        self.total += 1;
    }
    fn edge(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let from = from.checked_sub(self.first)?;
        let to = to.checked_sub(self.first)?;
        (from < self.visible.len() && to < self.visible.len()).then_some((from, to))
    }
}

// Reserve half the page for each source, then fill any unused slots
// from the other. Compute both offsets directly even on a distant page.
fn columns<T>(
    first: usize,
    left: usize,
    right: usize,
    mut task: impl FnMut(usize) -> T,
    mut file: impl FnMut(usize) -> T,
) -> Vec<T> {
    let split = |offset: usize| {
        let offset = offset.min(left + right);
        let l = left.min((offset / 2).max(offset.saturating_sub(right)));
        (l, offset - l)
    };
    let (a, b) = split(first);
    let (c, d) = split(first + PAGE_SIZE);
    (a..c).map(&mut task).chain((b..d).map(&mut file)).collect()
}

// Translate an index in a filtered list to its original position. Exclusions
// are sorted original positions of sessions already shown as tasks or live threads.
fn saved_index(mut index: usize, excluded: &[usize]) -> usize {
    for &hidden in excluded {
        if hidden > index {
            break;
        }
        index += 1;
    }
    index
}

pub(super) struct Press {
    origin: Pos2,
    target: Option<egui::Id>,
}

pub(super) struct Drag {
    key: Option<String>,
    start: Vec2,
    origin: Pos2,
}

impl Map {
    fn advance_camera(
        &mut self,
        ui: &egui::Ui,
        viewport: &mut crate::viewport::Viewport,
        reduced: bool,
    ) {
        // egui captured the press against the last painted frame. Stop
        // BEFORE interpolation so unprojection uses that same pose.
        if ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .press_origin()
                    .or(i.pointer.interact_pos())
                    .is_some_and(|p| ui.clip_rect().contains(p))
        }) {
            self.transition = None;
        }
        if let Some((center, scale)) = viewport.sample_camera(&mut self.transition, reduced) {
            self.state.camera = Camera { center, scale };
            self.changed();
        }
    }

    fn update_drag(&mut self, ui: &egui::Ui) {
        let Some(drag) = &self.drag else { return };
        let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let delta = (pos - drag.origin) / self.state.camera.scale;
        if let Some(key) = &drag.key {
            if self.state.positions.get(key) == Some(&(drag.start + delta)) {
                return;
            }
            self.state.positions.insert(key.clone(), drag.start + delta);
        } else {
            if self.state.camera.center == drag.start - delta {
                return;
            }
            self.state.camera.center = drag.start - delta;
        }
        self.changed();
    }
}

struct Card<'a> {
    project: &'a Project,
    key: String,
    position: Vec2,
    id: egui::Id,
    node: Option<NodeAction<'a>>,
}

/// egui owns pointer capture and accessibility. A captured pointer event
/// belongs to the canvas, but only the world stack chooses its destination.
struct Cards<'a> {
    pick: crate::viewport::WorldPick<Card<'a>>,
    overlay: crate::viewport::WorldOverlay,
    keyboard: Option<Card<'a>>,
    clicked: bool,
    double: bool,
    drag_started: bool,
}

impl<'a> Cards<'a> {
    fn new(ui: &egui::Ui, map: &Map, viewport: &crate::viewport::Viewport, scene: &Scene) -> Self {
        let rect = ui.max_rect();
        let origin = map
            .press
            .as_ref()
            .map(|p| p.origin)
            .or_else(|| ui.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos())));
        Self {
            overlay: viewport.overlay(scene, rect),
            pick: scene.picker(
                origin
                    .filter(|p| ui.clip_rect().contains(*p))
                    .map(|p| p - rect.min),
            ),
            keyboard: None,
            clicked: false,
            double: false,
            drag_started: false,
        }
    }

    fn capture(&mut self, r: &egui::Response) -> bool {
        self.drag_started |= r.drag_started();
        self.double |= r.double_clicked();
        let primary = r.clicked_by(egui::PointerButton::Primary);
        self.clicked |= primary;
        r.clicked() && !primary
    }

    fn dispatch(
        self,
        ui: &egui::Ui,
        map: &mut Map,
        action: &mut Option<Action>,
        activity: &mut Activity,
    ) {
        let pointer_hit = self.pick.finish();
        let target = pointer_hit.as_ref().map(|c| c.id);
        if let Some(origin) =
            ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed()))
        {
            map.press = Some(Press { origin, target });
        }
        let keyboard = self.keyboard.is_some();
        if !keyboard
            && ((!self.clicked && !self.drag_started)
                || map.press.as_ref().is_some_and(|p| p.target != target))
        {
            return;
        }
        let hit = self.keyboard.or(pointer_hit);
        if let Some(card) = &hit {
            ui.memory_mut(|m| m.request_focus(card.id));
            map.selected = Some(card.project.path.clone());
        }
        if let Some(Card {
            node: Some(NodeAction::Page(page)),
            key,
            ..
        }) = &hit
        {
            if !self.drag_started {
                map.detail_pages
                    .insert((key.clone(), map.state.lens), *page);
                ui.ctx().request_repaint();
            }
            return;
        }
        if self.drag_started && !keyboard {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                let (key, start) = hit.map_or((None, map.state.camera.center), |card| {
                    (Some(card.key), card.position)
                });
                map.drag = Some(Drag { key, start, origin });
                // Include motion below the drag threshold even if the next
                // frame already contains the button release.
                map.update_drag(ui);
                ui.ctx().request_repaint();
            }
            return;
        }
        let Some(card) = hit else {
            map.selected = None;
            return;
        };
        match card.node {
            Some(NodeAction::Capacity) => map.inspector = true,
            Some(NodeAction::Peek(item)) => activity.peek_item(item, Some(card.id)),
            Some(NodeAction::Visit(page)) => *action = Some(Action::Visit(page)),
            Some(NodeAction::Info(_) | NodeAction::Page(_)) => {}
            None if self.double && map.state.camera.scale >= REGION => {
                *action = Some(Action::Open(card.project.path.clone()));
            }
            None if self.double => map.center_on = Some(card.key),
            None => {}
        }
    }
}

impl Desktop {
    pub(in crate::desktop) fn portfolio(
        &mut self,
        ui: &mut egui::Ui,
        action: &mut Option<Action>,
        projection: &ActivityProjection,
        viewport: &mut crate::viewport::Viewport,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Portfolio");
            ui.separator();
            ui.selectable_value(&mut self.map.list, false, "Map");
            ui.selectable_value(&mut self.map.list, true, "List");
            if ui.button("Open folder…").clicked() {
                self.folder = Some(String::new());
            }
            if self.map.store.is_none() {
                ui.weak("Session only").on_hover_text(
                    "Map changes stay in this window. Another window may own the saved atlas.",
                );
            }
        });
        let filter_changed = self.atlas.filters(ui, projection);
        let map = &mut self.map;
        let mut zoom = 1.;
        let mut enter = false;
        ui.horizontal_wrapped(|ui| {
            let find = ui.add(
                egui::TextEdit::singleline(&mut map.search)
                    .desired_width(146.)
                    .hint_text("Find a project…"),
            );
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
                find.request_focus();
            }
            enter = find.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if find.changed() || filter_changed {
                map.list_page = 0;
            }
            ui.weak(if cfg!(target_os = "macos") {
                "⌘F"
            } else {
                "Ctrl+F"
            })
            .on_hover_text("Press Enter to open a single match");
            if map.list {
                return;
            }
            if ui.button("Locate").clicked() {
                map.fit = true;
            }
            ui.separator();
            for lens in Lens::ALL {
                if ui
                    .selectable_value(&mut map.state.lens, lens, lens.name())
                    .changed()
                {
                    map.graphs.clear();
                    map.changed();
                }
            }
            ui.separator();
            if ui.button("−").clicked() {
                zoom = 0.75;
            }
            ui.monospace(format!("{:.0}%", map.state.camera.scale * 100.));
            if ui.button("+").clicked() {
                zoom = 1.33333;
            }
            if ui.button("Fit").clicked() {
                map.fit = true;
            }
            if map.state.lens.domain().is_some() && ui.button("Refresh").clicked() {
                map.graphs.clear();
            }
        });
        if ui.input(|i| {
            i.pointer.any_pressed() || !(i.pointer.any_down() || i.pointer.any_released())
        }) {
            map.drag = None;
            map.press = None;
        }
        map.update_drag(ui);
        let query = map.search.trim().to_lowercase();
        let mut sites = Vec::new();
        let mut placement = None;
        let loaded: HashMap<_, _> = self.work.iter().map(|w| (w.root.as_path(), w)).collect();
        let mut by_project = HashMap::<_, Vec<_>>::new();
        for item in projection
            .portfolio()
            .filter(|item| self.atlas.includes(item))
        {
            by_project
                .entry(item.target.project.as_path())
                .or_default()
                .push(item);
        }
        for p in &self.projects.rows {
            let open = loaded.get(p.path.as_path()).copied();
            let replaced = open.is_some_and(|w| {
                !self
                    .projects
                    .matches_workspace(&p.path, w.identity.as_deref())
            });
            let work = open.filter(|_| !replaced);
            let (key, position) = if map.list {
                (String::new(), Vec2::ZERO)
            } else {
                let identity = self
                    .projects
                    .identities
                    .get(&p.path)
                    .or_else(|| work.and_then(|w| w.identity.as_ref()));
                map.place_project(&p.path, identity, &mut placement)
            };
            if !query.is_empty()
                && !p.name.to_lowercase().contains(&query)
                && !p.path.to_string_lossy().to_lowercase().contains(&query)
            {
                continue;
            }
            let items = by_project
                .remove(p.path.as_path())
                .filter(|_| !replaced)
                .unwrap_or_default();
            if items.is_empty() && !self.atlas.all() {
                continue;
            }
            sites.push(Site {
                project: p,
                key,
                position,
                work,
                items,
            });
        }
        if enter && let [site] = sites.as_slice() {
            *action = Some(Action::Open(site.project.path.clone()));
        }
        if map.list {
            map.graphs.clear();
            map.portfolio_list(ui, action, &sites, &mut self.activity, self.atlas.all());
            return;
        }
        if enter {
            map.fit = true;
        }
        ui.add_space(5.);
        let height = (ui.available_height() - 34.).max(60.);
        let (rect, background) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        field.set_clip_rect(rect.intersect(ui.clip_rect()));
        let reduced = self.work[self.current].layouts.reduced_motion;
        let origin = map.state.camera;
        let navigating = map.fit || map.center_on.is_some();
        let bounds = sites.iter().fold(Rect::NOTHING, |r, s| {
            r.union(Rect::from_center_size(s.position.to_pos2(), CELL))
        });
        if map.fit {
            map.fit = false;
            if bounds.is_positive() {
                map.state.camera = Camera::fit(rect.size(), bounds);
                map.changed();
            }
        }
        if let Some(key) = map.center_on.take()
            && let Some(site) = sites.iter().find(|s| s.key == key)
        {
            map.state.camera = Camera {
                center: site.position,
                scale: 2.15,
            };
            map.changed();
        }
        if navigating {
            let end = map.state.camera;
            map.transition =
                Some(viewport.move_camera((origin.center, origin.scale), (end.center, end.scale)));
        }
        map.advance_camera(&field, viewport, reduced);
        let pointer = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|p| rect.contains(*p) && ui.rect_contains_pointer(rect));
        if pointer.is_some()
            && map.press.is_none()
            && !ui.input(|i| i.pointer.any_down() || i.pointer.any_pressed())
        {
            zoom *= ui.input(|i| (i.smooth_scroll_delta().y * 0.004).exp() * i.zoom_delta());
        }
        if (zoom - 1.).abs() > 0.0001
            || (map.drag.is_some() && ui.input(|i| i.pointer.delta() != Vec2::ZERO))
        {
            map.transition = None;
            viewport.request_rate(120);
        }
        let previous_scale = map.state.camera.scale;
        if (zoom - 1.).abs() > 0.0001 {
            map.state
                .camera
                .zoom(rect, pointer.unwrap_or(rect.center()), zoom);
            map.changed();
        }
        let camera = map.state.camera;
        let slot = field.painter().add(egui::Shape::Noop);
        let mut scene = grid(&field, rect, camera);
        let entering = previous_scale < REGION && camera.scale >= REGION && pointer.is_some();
        let direct = zoom > 1. && camera.scale >= 2.7 && ui.input(|i| i.modifiers.command);
        if entering || direct {
            // Last drawn wins where project regions overlap. Empty gutters
            // between cards are pan space, even during deliberate zoom.
            let hit = pointer
                .and_then(|p| scene.unproject(p - rect.min))
                .and_then(|point| {
                    sites.iter().rev().find(|site| {
                        Rect::from_center_size(site.position.to_pos2(), REGION_SIZE).contains(point)
                    })
                });
            if entering {
                map.selected = hit.map(|s| s.project.path.clone());
            }
            if direct && let Some(site) = hit {
                map.last_step = Some(ui.input(|i| i.time));
                *action = Some(Action::Open(site.project.path.clone()));
            }
        }
        if camera.scale < REGION || map.state.lens.domain().is_none() {
            map.graphs.clear();
        }
        if !map.graphs.is_empty() {
            let visible: HashSet<_> = sites
                .iter()
                .filter(|s| {
                    s.work.is_some()
                        && rect
                            .expand2(CELL * camera.scale * 0.6)
                            .contains(camera.screen(rect, s.position))
                })
                .map(|s| &s.key)
                .collect();
            map.graphs.retain(|id, _| visible.contains(id));
        }

        if sites.is_empty() {
            field.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No matching projects",
                FontId::proportional(16.),
                ui.visuals().weak_text_color(),
            );
        }
        let mut cards = Cards::new(&field, map, viewport, &scene);
        cards.capture(&background);
        for site in &sites {
            let center = camera.screen(rect, site.position);
            if !rect.expand2(CELL * camera.scale * 0.6).contains(center) {
                continue;
            }
            map.site(&mut field, site, &mut scene, &mut cards);
        }
        cards.dispatch(ui, map, action, &mut self.activity);
        viewport.present_at(scene, field.painter(), rect, slot);
        if rect.width() > 600.
            && rect.height() > 320.
            && bounds.is_positive()
            && !(rect.contains(camera.screen(rect, bounds.min.to_vec2()))
                && rect.contains(camera.screen(rect, bounds.max.to_vec2())))
        {
            map.overview(&mut field, rect, &sites, bounds);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            map.drag = None;
            map.press = None;
        }
        let mut tool = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(site) = sites.iter().find(|s|map.selected.as_ref()==Some(&s.project.path)){
                ui.strong(site.project.name.chars().take(32).collect::<String>());
                if ui.button("Zoom to project").clicked(){map.center_on=Some(site.key.clone());}
                if ui.button("Open workspace").clicked(){*action=Some(Action::Open(site.project.path.clone()));}
                if let Some(item) = site.items.first() {
                    let peek = ui.button("Preview activity");
                    if peek.clicked() {
                        self.activity.peek_item(item, Some(peek.id));
                    }
                    if map.state.lens == Lens::Activity && ui.button("Open activity").clicked() {
                        *action = Some(Action::Visit(Page::Detail(
                            item.target.project.clone(),
                            item.target.session.clone(),
                            Detail::Activity,
                        )));
                    }
                }
                let label = match map.state.lens {
                    Lens::Resources => {
                        if site.work.is_some_and(|w| !w.runtime.engine().is_ssh_project()) && ui.button("Subagent slots").clicked() {
                            map.inspector = true;
                        }
                        "Manage agents"
                    },
                    Lens::Health => "Inspect services",
                    Lens::Dependencies | Lens::Knowledge => "Open graph",
                    Lens::Activity => return,
                };
                if site.work.is_some() && ui.button(label).clicked() {
                    tool = Some(site.project.path.clone());
                }
            }else{
                ui.weak(format!("{} projects   ·   Scroll to zoom   ·   Drag to pan or move   ·   Shift+Arrows to move focused card",sites.len()));
            }
        });
        if let Some(path) = tool
            && let Some(w) = self.work.iter_mut().find(|w| w.root == path)
        {
            match map.state.lens {
                Lens::Resources => w.layouts.show(Pane::Projects),
                Lens::Health => w.layouts.show(Pane::Services),
                Lens::Dependencies | Lens::Knowledge => {
                    w.open_graph(map.state.lens == Lens::Knowledge)
                }
                Lens::Activity => return,
            }
            *action = Some(Action::Open(w.root.clone()));
        }
    }
}

fn grid(ui: &egui::Ui, rect: Rect, camera: Camera) -> Scene {
    let background = ui.visuals().extreme_bg_color;
    let mut scene = Scene::world(
        ui.id().with("portfolio-world"),
        rect.size(),
        ui.ctx().pixels_per_point(),
        background,
        camera.center,
        camera.scale,
    );
    let mut step = 28.;
    while step * camera.scale < 18. {
        step *= 2.;
    }
    while step * camera.scale > 36. {
        step *= 0.5;
    }
    // The dot field advances in tiles. Normal pans within a tile move only
    // the camera, leaving the existing geometry on the GPU.
    let tile = step * 8.;
    let bounds = Rect::from_center_size(camera.center.to_pos2(), rect.size() / camera.scale);
    let color = background.blend(ui.visuals().weak_text_color().gamma_multiply(0.20));
    let size = Vec2::splat(1.65 / camera.scale);
    let range = |a: f32, b: f32| ((a / tile).floor() as i64 * 8)..=((b / tile).ceil() as i64 * 8);
    for x in range(bounds.left(), bounds.right()) {
        for y in range(bounds.top(), bounds.bottom()) {
            scene.plate(
                Rect::from_center_size(egui::pos2(x as f32 * step, y as f32 * step), size),
                0.,
                color,
            );
        }
    }
    scene
}
fn text(ui: &egui::Ui, rect: Rect, label: &str, size: f32, color: Color32) {
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let galley = painter.layout(
        label.to_owned(),
        FontId::proportional(size),
        color,
        f32::INFINITY,
    );
    painter.galley(
        rect.left_center() - vec2(0., galley.size().y / 2.),
        galley,
        color,
    );
}

// Reserve cells only when adding projects. A manually moved region can
// exclude up to four neighbouring grid centres. Child nodes are local.
struct Placement {
    occupied: HashSet<(i32, i32)>,
    cells: Box<dyn Iterator<Item = (i32, i32)>>,
}
impl Placement {
    fn new(positions: &BTreeMap<String, Vec2>) -> Self {
        let mut occupied = HashSet::new();
        for (id, pos) in positions {
            if id.contains('/') && !id.starts_with("path:") {
                continue;
            }
            let grid = *pos / CELL;
            for x in [grid.x.floor(), grid.x.ceil()] {
                for y in [grid.y.floor(), grid.y.ceil()] {
                    if (grid.x - x).abs() < 0.85 && (grid.y - y).abs() < 0.85 {
                        occupied.insert((x as i32, y as i32));
                    }
                }
            }
        }
        let first = [0, -1, 1]
            .into_iter()
            .flat_map(|y| [0, -1, 1].map(|x| (x, y)));
        let rings = (2..)
            .flat_map(|r: i32| (-r..r).flat_map(move |i| [(i, -r), (r, i), (-i, r), (-r, -i)]));
        Self {
            occupied,
            cells: Box::new(first.chain(rings)),
        }
    }
    fn next(&mut self) -> Vec2 {
        let (x, y) = self
            .cells
            .find(|cell| !self.occupied.contains(cell))
            .expect("unbounded grid");
        vec2(x as f32, y as f32) * CELL
    }
}

impl Map {
    fn portfolio_list(
        &mut self,
        ui: &mut egui::Ui,
        action: &mut Option<Action>,
        sites: &[Site<'_>],
        activity: &mut Activity,
        all: bool,
    ) {
        const PAGE: usize = 50;
        if sites.is_empty() {
            ui.weak("No projects match this filter.");
            return;
        }
        let last = (sites.len() - 1) / PAGE;
        self.list_page = self.list_page.min(last);
        ui.horizontal_wrapped(|ui| {
            ui.label(if sites.len() == 1 {
                "1 project".to_owned()
            } else {
                format!("{} projects", sites.len())
            });
            if last > 0 {
                if ui
                    .add_enabled(self.list_page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.list_page -= 1;
                }
                ui.label(format!("{} / {}", self.list_page + 1, last + 1));
                if ui
                    .add_enabled(self.list_page < last, egui::Button::new("Next"))
                    .clicked()
                {
                    self.list_page += 1;
                }
            }
            if sites.len() == 1 {
                ui.weak("Enter to open from search");
            }
        });
        egui::ScrollArea::vertical()
            .id_salt(("portfolio", self.list_page))
            .show(ui, |ui| {
                for site in sites.iter().skip(self.list_page * PAGE).take(PAGE) {
                    let p = site.project;
                    ui.push_id(&p.path, |ui| {
                        ui.separator();
                        if ui
                            .button(RichText::new(&p.name).strong().size(17.))
                            .clicked()
                        {
                            *action = Some(Action::Open(p.path.clone()));
                        }
                        ui.weak(p.path.display().to_string());
                        ui.horizontal_wrapped(|ui| {
                            for item in &site.items {
                                let button =
                                    ui.button(item.label()).on_hover_text("Peek at activity");
                                if button.clicked() {
                                    activity.peek_item(item, Some(button.id));
                                }
                            }
                        });
                        if all && let Some(w) = site.work {
                            for (id, name) in w.rows().into_iter().take(5) {
                                if ui.link(name).clicked() {
                                    *action = Some(Action::Visit(Page::Thread(w.root.clone(), id)));
                                }
                            }
                        }
                        ui.add_space(12.);
                    });
                }
            });
    }
    fn place_project(
        &mut self,
        path: &std::path::Path,
        identity: Option<&String>,
        placement: &mut Option<Placement>,
    ) -> (String, Vec2) {
        let fallback = format!("path:{}", path.display());
        let key = if let Some(id) = identity {
            if let Some(pos) = self.state.positions.remove(&fallback) {
                self.state.positions.entry(id.clone()).or_insert(pos);
                if let Some(slots) = self.state.slots.remove(&fallback) {
                    self.state.slots.entry(id.clone()).or_insert(slots);
                }
                self.changed();
            }
            id.clone()
        } else {
            fallback
        };
        let position = self.place(&key, placement);
        (key, position)
    }

    fn place(&mut self, key: &str, placement: &mut Option<Placement>) -> Vec2 {
        if let Some(pos) = self.state.positions.get(key) {
            return *pos;
        }
        let pos = placement
            .get_or_insert_with(|| Placement::new(&self.state.positions))
            .next();
        self.state.positions.insert(key.to_owned(), pos);
        self.changed();
        pos
    }
    // Treat each repeat as a screen-space step, including when multiple input
    // events arrive before one reactive frame. Only the focused card owns it.
    fn nudge(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        project: &std::path::Path,
        key: &str,
        point: Vec2,
        limit: Option<Vec2>,
    ) {
        if !response.has_focus() || self.drag.is_some() || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        let mut delta = Vec2::ZERO;
        ui.input_mut(|input| {
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                if *modifiers != Modifiers::SHIFT {
                    return true;
                }
                delta += match key {
                    Key::ArrowUp => -Vec2::Y,
                    Key::ArrowDown => Vec2::Y,
                    Key::ArrowLeft => -Vec2::X,
                    Key::ArrowRight => Vec2::X,
                    _ => return true,
                };
                false
            })
        });
        if delta == Vec2::ZERO {
            return;
        }
        // egui schedules directional focus navigation before rendering widgets.
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        let scale = self.state.camera.scale;
        let mut next = point + delta * 12. / scale;
        if let Some(max) = limit {
            next = next.clamp(Vec2::ZERO, max);
        }
        if next == point {
            return;
        }
        let moved = response.rect.translate((next - point) * scale);
        let clip = ui.clip_rect();
        let room = ((clip.size() - moved.size()) * 0.5 - Vec2::splat(8.)).max(Vec2::ZERO);
        let offset = moved.center() - clip.center();
        self.transition = None;
        self.state.camera.center += (offset - offset.clamp(-room, room)) / scale;
        self.selected = Some(project.to_owned());
        self.state.positions.insert(key.to_owned(), next);
        self.changed();
        ui.ctx().request_repaint();
    }

    fn movable(ui: &mut egui::Ui, key: &str, rect: Rect, name: &str) -> egui::Response {
        let r = ui
            .interact(rect, ui.id().with(key), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text("Shift+Arrows to move");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        r
    }
    fn site<'a>(
        &mut self,
        ui: &mut egui::Ui,
        site: &Site<'a>,
        scene: &mut Scene,
        cards: &mut Cards<'a>,
    ) {
        let center = self.state.camera.screen(ui.max_rect(), site.position);
        let scale = self.state.camera.scale;
        let near = scale >= REGION;
        let far = scale < 0.65;
        let size = if near {
            REGION_SIZE * scale
        } else if far {
            vec2(288., 112.) * scale
        } else {
            vec2(282., 152.) * scale
        };
        let rect = Rect::from_center_size(center, size);
        let project = site.project;
        let selected = self.selected.as_ref() == Some(&project.path);
        let blocked = site
            .items
            .iter()
            .filter(|i| i.status.needs_attention())
            .count();
        let running = site
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.status,
                    ActivityStatus::Running
                        | ActivityStatus::RemoteRun
                        | ActivityStatus::WorkerActive
                )
            })
            .count();
        let ready = site
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.status,
                    ActivityStatus::Done
                        | ActivityStatus::Recovered(qt_core::activity::RunOutcome::Completed)
                )
            })
            .count();
        let accent = if blocked > 0 {
            ui.visuals().warn_fg_color
        } else if running > 0 || selected {
            ui.visuals().hyperlink_color
        } else if ready > 0 {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let top = if near {
            Rect::from_min_size(rect.min, vec2(size.x, 65.))
        } else {
            rect
        };
        let status = if blocked > 0 {
            if blocked == 1 {
                "1 needs attention".into()
            } else {
                format!("{blocked} need attention")
            }
        } else if running > 0 {
            format!("{running} running")
        } else if ready > 0 {
            format!("{ready} completed")
        } else if site.work.is_some() {
            "Open".into()
        } else {
            "Saved project".into()
        };
        let r = Self::movable(ui, &site.key, top, &project.name).on_hover_text(format!(
            "{} · {status}\n{}",
            project.name,
            project.path.display()
        ));
        self.nudge(ui, &r, &site.project.path, &site.key, site.position, None);
        let world_rect = Rect::from_center_size(site.position.to_pos2(), size / scale);
        let target = || Card {
            project,
            key: site.key.clone(),
            position: site.position,
            id: r.id,
            node: None,
        };
        if cards.capture(&r) {
            cards.keyboard = Some(target());
        }
        cards.pick.offer(world_rect, 13. / scale, |p| {
            (!near || p.y <= world_rect.top() + 65. / scale).then(target)
        });
        let p = ui.painter();
        // At continental scale one world plate carries project status.
        // Avoid fitting a title or count into a handful of pixels.
        if size.x < 55. {
            let focused = r.hovered() || r.has_focus() || selected;
            let tint = if focused {
                ui.visuals().hyperlink_color
            } else if blocked + running + ready > 0 {
                accent
            } else if site.work.is_some() {
                ui.visuals().hyperlink_color.gamma_multiply(0.72)
            } else {
                accent.gamma_multiply(0.35)
            };
            let fill = ui.visuals().extreme_bg_color.blend(tint);
            scene.plate(world_rect, 13. / scale, fill);
            if focused {
                p.rect_stroke(
                    rect.expand(1.),
                    8.,
                    Stroke::new(1., ui.visuals().strong_text_color()),
                    StrokeKind::Outside,
                );
            }
            return;
        }
        // The contour also marks the area that will expand at project scale.
        if !near {
            let territory = Rect::from_center_size(center, CELL * scale * 0.93);
            let tint = if site.work.is_some() {
                ui.visuals().hyperlink_color
            } else {
                accent
            };
            scene.plate(
                Rect::from_center_size(site.position.to_pos2(), CELL * 0.93),
                32. / scale,
                ui.visuals()
                    .extreme_bg_color
                    .blend(tint.gamma_multiply(0.036)),
            );
            p.rect_stroke(
                territory,
                32.,
                Stroke::new(1., tint.gamma_multiply(0.15)),
                StrokeKind::Inside,
            );
        }
        let border = if selected || r.hovered() || r.has_focus() {
            Stroke::new(1.6, ui.visuals().hyperlink_color)
        } else {
            Stroke::new(1., accent.gamma_multiply(0.45))
        };
        let shadow = ui
            .visuals()
            .extreme_bg_color
            .blend(Color32::from_black_alpha(23));
        scene.plate(
            world_rect.translate(vec2(0., 4. / scale)),
            13. / scale,
            shadow,
        );
        let fill = ui
            .visuals()
            .window_fill
            .blend(accent.gamma_multiply(if selected { 0.09 } else { 0.035 }));
        scene.plate(world_rect, 13. / scale, fill);
        cards.overlay.cover(p, rect, 13, fill);
        p.rect_stroke(rect, 13., border, StrokeKind::Inside);
        if far {
            p.circle_filled(rect.left_center() + vec2(10., 0.), 3.5, accent);
            if size.x > 85. {
                text(
                    ui,
                    rect.shrink2(vec2(18., 0.)),
                    &project.name,
                    12.,
                    ui.visuals().text_color(),
                );
            }
            if blocked + running + ready > 0 {
                p.text(
                    rect.right_center() - vec2(6., 0.),
                    Align2::RIGHT_CENTER,
                    (blocked + running + ready).to_string(),
                    FontId::proportional(12.),
                    accent,
                );
            }
            return;
        }
        let x = rect.left() + 16.;
        let width = size.x - 32.;
        let row =
            |y: f32, h: f32| Rect::from_min_size(egui::pos2(x, rect.top() + y), vec2(width, h));
        let marker = row(10., 22.).left_center() + vec2(5., 0.);
        p.circle_filled(marker, 8., accent.gamma_multiply(0.15));
        p.circle_filled(marker, 4., accent);
        if blocked > 0 {
            let badge = rect.right_top() + vec2(-23., 22.);
            p.circle_filled(badge, 11., accent.gamma_multiply(0.16));
            p.text(
                badge,
                Align2::CENTER_CENTER,
                blocked.to_string(),
                FontId::proportional(13.),
                accent,
            );
        }
        text(
            ui,
            row(10., 22.)
                .translate(vec2(21., 0.))
                .intersect(rect.shrink2(vec2(42., 0.))),
            &project.name,
            if near { 19. } else { 16. },
            ui.visuals().strong_text_color(),
        );
        text(ui, row(35., 18.), &status, 13., accent);
        if !near {
            let info = match self.state.lens {
                Lens::Activity => site
                    .items
                    .first()
                    .map(|i| i.activity_name.clone())
                    .unwrap_or_else(|| format!("{} agents configured", project.subagents.len())),
                Lens::Dependencies => "Zoom in for call relationships".into(),
                Lens::Knowledge => format!("{} reference files", project.files.len()),
                Lens::Health => health(site.work),
                Lens::Resources => capacity_label(site),
            };
            text(ui, row(62., 20.), &info, 13., ui.visuals().text_color());
            if size.y > 120. {
                text(
                    ui,
                    row(size.y - 34., 18.),
                    &project.path.display().to_string(),
                    12.,
                    ui.visuals().weak_text_color(),
                );
            }
            return;
        }
        p.hline(
            rect.x_range().shrink(14.),
            rect.top() + 60.,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        self.details(ui, site, (rect, scene), cards);
    }
}
fn health(w: Option<&Workspace>) -> String {
    match w {
        None => "Open to inspect services".into(),
        Some(w) if w.files.dirty() => "Unsaved changes".into(),
        Some(w) if w.busy() => "Working".into(),
        Some(_) => "No pending edits".into(),
    }
}

impl Map {
    fn detail_controls<'a>(
        &self,
        ui: &mut egui::Ui,
        site: &Site<'a>,
        rect: Rect,
        cards: &mut Cards<'a>,
        page: usize,
        count: usize,
    ) {
        let center = rect.right_top() + vec2(-90., 43.);
        let label = format!("{} / {count}", page + 1);
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.),
            ui.visuals().text_color(),
        );
        for (direction, title, glyph, dest) in [
            (-1., "Previous", "‹", page.checked_sub(1)),
            (1., "Next", "›", (page + 1 < count).then_some(page + 1)),
        ] {
            let area = Rect::from_center_size(center + vec2(direction * 57., 0.), vec2(34., 26.));
            let id = ui.id().with((&site.key, self.state.lens.name(), title));
            let enabled = dest.is_some();
            let response = ui.interact(
                area,
                id,
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let name = format!(
                "{title} {} page · {} · page {} of {count}",
                self.state.lens.name(),
                site.project.name,
                page + 1
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &name)
            });
            let style = ui.style().interact(&response);
            ui.painter().rect_filled(area, 6., style.weak_bg_fill);
            if response.has_focus() {
                ui.painter()
                    .rect_stroke(area, 6., style.fg_stroke, StrokeKind::Inside);
            }
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(20.),
                if enabled {
                    style.fg_stroke.color
                } else {
                    ui.visuals().weak_text_color()
                },
            );
            let scale = self.state.camera.scale;
            let world = site.position + (area.center() - rect.center()) / scale;
            let bounds = Rect::from_center_size(world.to_pos2(), area.size() / scale);
            let target = || {
                dest.map(|n| Card {
                    project: site.project,
                    key: site.key.clone(),
                    position: site.position,
                    id,
                    node: Some(NodeAction::Page(n)),
                })
            };
            if enabled && cards.capture(&response) {
                cards.keyboard = target();
            }
            cards.pick.offer(bounds, 0., |_| target());
            response.on_hover_text(name);
        }
    }

    fn details<'a>(
        &mut self,
        ui: &mut egui::Ui,
        site: &Site<'a>,
        (rect, scene): (Rect, &mut Scene),
        cards: &mut Cards<'a>,
    ) {
        let lens = self.state.lens;
        let page_key = (site.key.clone(), lens);
        let page = self
            .detail_pages
            .get(&page_key)
            .copied()
            .unwrap_or_default();
        let mut nodes = DetailPage::new(page);
        let mut waiting = false;
        let mut links = Vec::new();
        let mut info = String::new();
        let visit = |detail| {
            NodeAction::Visit(Page::Detail(
                site.project.path.clone(),
                site.work
                    .map(|w| w.threads[w.selected].id.clone())
                    .unwrap_or_default(),
                detail,
            ))
        };
        if let Some(domain) = lens.domain() {
            if let Some(w) = site.work {
                let sources = self.graphs.entry(site.key.clone()).or_default();
                match sources.portfolio(&w.runtime, &w.files, domain) {
                    Ok(Some(graph)) => {
                        info = crate::graph::summary(graph);
                        for n in &graph.nodes {
                            nodes.push(|| Node {
                                key: format!("graph/{}/{}", lens.name(), n.id),
                                label: n.label.clone(),
                                action: n
                                    .path
                                    .as_ref()
                                    .filter(|path| trail::relative(path))
                                    .map_or_else(
                                        || NodeAction::Info(n.kind.clone()),
                                        |path| visit(Detail::Artifact(path.clone())),
                                    ),
                            });
                        }
                        for edge in &graph.edges {
                            if let Some(pair) = nodes.edge(edge.from, edge.to) {
                                links.push(pair);
                            }
                        }
                    }
                    Err(e) => info = e.to_owned(),
                    Ok(None) => {
                        waiting = true;
                        info = "Reading relationships…".into();
                    }
                }
            } else {
                info = "Enter project to load relationships".into();
            }
            if lens == Lens::Knowledge {
                for path in &site.project.files {
                    let local = path.strip_prefix(&site.project.path).unwrap_or(path);
                    nodes.push(|| Node {
                        key: format!("ref/{}", path.display()),
                        label: format!("Reference · {}", local.display()),
                        action: if trail::relative(local) {
                            visit(Detail::Artifact(local.to_owned()))
                        } else {
                            NodeAction::Info(path.display().to_string())
                        },
                    });
                }
            }
        } else {
            if lens == Lens::Resources
                && site
                    .work
                    .is_some_and(|w| !w.runtime.engine().is_ssh_project())
            {
                nodes.push(|| Node {
                    key: "capacity".into(),
                    label: "Adjust subagent slots".into(),
                    action: NodeAction::Capacity,
                });
            }
            let mut seen = HashSet::new();
            let mut tasks = site
                .items
                .iter()
                .copied()
                .filter(|item| seen.insert(item.target.session.as_str()));
            let activity = |item: &'a ActivityItem| Node {
                key: format!("activity/{}", item.target.session),
                label: format!("{} · {}", item.status.label(), item.activity_name),
                action: NodeAction::Peek(item),
            };
            if lens == Lens::Activity
                && let Some(w) = site.work
            {
                let mut live: Vec<_> = tasks.map(Entry::Task).collect();
                live.extend(
                    w.threads
                        .iter()
                        .rev()
                        .filter(|t| !seen.contains(t.id.as_str()))
                        .map(|t| Entry::Thread(&t.id, &t.name)),
                );
                let mut excluded: Vec<_> = seen
                    .iter()
                    .copied()
                    .chain(w.threads.iter().map(|t| t.id.as_str()))
                    .flat_map(|id| w.saved_positions(id).iter().copied())
                    .collect();
                excluded.sort_unstable();
                excluded.dedup();
                let files = w.files.atlas_paths();
                let threads = live.len() + w.saved.len() - excluded.len();
                nodes.total = threads + files.len();
                nodes.visible = columns(
                    nodes.first,
                    threads,
                    files.len(),
                    |index| {
                        if index < live.len() {
                            live[index]
                        } else {
                            let row = &w.saved[saved_index(index - live.len(), &excluded)];
                            Entry::Thread(&row.id, &row.title)
                        }
                    },
                    |index| Entry::File(&files[index]),
                )
                .into_iter()
                .map(|entry| match entry {
                    Entry::Task(item) => activity(item),
                    Entry::Thread(id, name) => Node {
                        key: format!("activity/{id}"),
                        label: format!("Thread · {name}"),
                        action: NodeAction::Visit(Page::Detail(
                            w.root.clone(),
                            id.to_owned(),
                            Detail::Activity,
                        )),
                    },
                    Entry::File(path) => Node {
                        key: format!("file/{}", path.display()),
                        label: path.display().to_string(),
                        action: visit(Detail::Artifact(path.to_owned())),
                    },
                })
                .collect();
                info = "Activities and files".into();
            } else {
                for item in &mut tasks {
                    nodes.push(|| activity(item));
                }
            }
            if let Some(w) = site.work {
                match lens {
                    Lens::Resources => {
                        for thread in &w.threads {
                            for worker in w.runtime.subagents().workers(&thread.id) {
                                nodes.push(|| Node {
                                    key: format!("worker/{}/{}", thread.id, worker.id),
                                    label: format!("{} · {}", worker.status, worker.name),
                                    action: NodeAction::Visit(Page::Detail(
                                        w.root.clone(),
                                        thread.id.clone(),
                                        Detail::Activity,
                                    )),
                                });
                            }
                        }
                    }
                    Lens::Health => {
                        let index = w.runtime.index_service().status();
                        info = if !index.last_error.is_empty() {
                            format!("Index · {}", index.last_error)
                        } else if index.scan_active {
                            format!("Indexing {}%", index.scan_progress_percent)
                        } else {
                            format!("{} · {} indexed files", health(Some(w)), index.files)
                        };
                        for pin in &w.workbench.pins {
                            nodes.push(|| Node {
                                key: format!("package/{}", pin.id),
                                label: format!("Active · {}", pin.id),
                                action: NodeAction::Info(pin.digest.clone()),
                            });
                        }
                    }
                    _ => {}
                }
            } else {
                info = "Enter project for local tools and files".into();
            }
            if lens == Lens::Resources || (lens == Lens::Activity && site.work.is_none()) {
                for agent in &site.project.subagents {
                    nodes.push(|| Node {
                        key: format!("agent/{}", agent.name),
                        label: format!("{} · {}", agent.name, agent.model),
                        action: NodeAction::Info("Configured agent".into()),
                    });
                }
                if lens == Lens::Resources {
                    info = capacity_label(site);
                }
            }
        }
        let count = nodes.total.div_ceil(PAGE_SIZE);
        // A notebook can briefly disappear during replacement or recovery.
        // An empty lens has no paging controls, so keep its last useful page
        // until there is a nonempty publication to clamp it against.
        if page > 0 && page >= count && !waiting && (count > 0 || lens.domain().is_none()) {
            self.detail_pages.insert(page_key, count.saturating_sub(1));
            ui.ctx().request_repaint();
            return;
        }
        let nodes = nodes.visible;
        let zoom = self.state.camera.scale;
        let origin = rect.min + vec2(0., 68.);
        let available = rect.height() - 86.;
        let step = available / 6.;
        let box_size = vec2(rect.width() / 2. - 22., (step - 6.).clamp(24., 39.));
        let caption = Rect::from_min_size(
            rect.min + vec2(rect.width() * 0.45, 32.),
            vec2(rect.width() * 0.51, 22.),
        );
        let mut caption = caption;
        if count > 1 {
            caption.max.x -= 154.;
            self.detail_controls(ui, site, rect, cards, page, count);
        }
        if caption.width() > 44. {
            text(ui, caption, &info, 12., ui.visuals().weak_text_color());
        }
        let mut boxes = Vec::new();
        let network = lens.domain().is_some();
        let box_size = if network {
            vec2(rect.width() * 0.33, box_size.y)
        } else {
            box_size
        };
        // Preserve places across changes of the active tab or thread. A new
        // item fills a vacant slot without renumbering the remaining items.
        if page == 0 && lens == Lens::Activity && site.work.is_some() {
            let slots = self.state.slots.entry(site.key.clone()).or_default();
            if assign_slots(slots, nodes.iter().map(|node| node.key.as_str())) {
                self.changed();
            }
        }
        let travel = (vec2(rect.width(), available) - box_size).max(Vec2::ZERO);
        for (i, node) in nodes.iter().enumerate() {
            let i = if page == 0 && lens == Lens::Activity {
                self.state
                    .slots
                    .get(&site.key)
                    .and_then(|slots| {
                        slots
                            .iter()
                            .take(12)
                            .position(|s| s.as_ref() == Some(&node.key))
                    })
                    .unwrap_or(i)
            } else {
                i
            };
            let key = format!("{}/{}", site.key, node.key);
            let pos = vec2(
                14. + (i / 6) as f32 * rect.width() / 2.,
                (i % 6) as f32 * step,
            ) / zoom;
            let pos = if network {
                let rows = nodes.len().div_ceil(2).max(1);
                let x = if i % 2 == 0 {
                    20.
                } else {
                    rect.width() - box_size.x - 20.
                };
                let y = available * ((i / 2) as f32 + 0.5) / rows as f32 - box_size.y * 0.5;
                vec2(x, y) / zoom
            } else {
                pos
            };
            let point = self.state.positions.get(&key).copied().unwrap_or(pos);
            let local = (point * zoom).clamp(Vec2::ZERO, travel);
            boxes.push((
                key,
                local / zoom,
                Rect::from_min_size(origin + local, box_size),
            ));
        }
        let accent = ui.visuals().hyperlink_color;
        for (from, to) in links {
            let a = boxes[from].2;
            let b = boxes[to].2;
            let (start, end) = if a.left() < b.left() {
                (a.right_center(), b.left_center())
            } else if b.left() < a.left() {
                (a.left_center(), b.right_center())
            } else {
                (a.center(), b.center())
            };
            if start != end {
                ui.painter().arrow(
                    start,
                    end - start,
                    Stroke::new(1.5, accent.gamma_multiply(0.7)),
                );
            }
        }
        for (node, (key, point, area)) in nodes.into_iter().zip(boxes) {
            let response = Self::movable(ui, &key, area, &node.label);
            self.nudge(
                ui,
                &response,
                &site.project.path,
                &key,
                point,
                Some(travel / zoom),
            );
            let emphasis =
                matches!(&node.action,NodeAction::Peek(item) if item.status.needs_attention());
            let color = if emphasis {
                ui.visuals().warn_fg_color
            } else if node.key.starts_with("file/") {
                ui.visuals().text_color()
            } else {
                accent
            };
            let fill = if response.hovered() || response.has_focus() {
                ui.visuals().selection.bg_fill
            } else {
                ui.visuals().panel_fill
            };
            let world = site.position - rect.size() / (2. * zoom) + vec2(0., 68. / zoom) + point;
            let bounds = Rect::from_min_size(world.to_pos2(), area.size() / zoom);
            scene.plate(bounds, 7. / zoom, fill);
            cards.overlay.cover(ui.painter(), area, 7, fill);
            ui.painter().rect_stroke(
                area,
                7.,
                Stroke::new(1., color.gamma_multiply(0.33)),
                StrokeKind::Inside,
            );
            text(ui, area.shrink2(vec2(9., 0.)), &node.label, 13., color);
            let keyboard = cards.capture(&response);
            let id = response.id;
            match &node.action {
                NodeAction::Capacity => response.on_hover_text("Manage new launches in Inspector"),
                NodeAction::Peek(item) => response.on_hover_text(item.label()),
                NodeAction::Visit(_) | NodeAction::Page(_) => response.on_hover_text(node.label),
                NodeAction::Info(detail) => {
                    response.on_hover_text(format!("{}\n{detail}", node.label))
                }
            };
            let card = || Card {
                project: site.project,
                key,
                position: point,
                id,
                node: Some(node.action),
            };
            if keyboard {
                cards.keyboard = Some(card());
            } else {
                cards.pick.offer(bounds, 7. / zoom, |_| Some(card()));
            }
        }
    }
}

impl Map {
    fn overview(&mut self, ui: &mut egui::Ui, rect: Rect, sites: &[Site<'_>], bounds: Rect) {
        let size = vec2(145., 91.);
        let mini = Rect::from_min_size(rect.right_bottom() - size - vec2(12., 12.), size);
        let response = ui
            .interact(mini, ui.id().with("overview"), Sense::click_and_drag())
            .on_hover_text("Move the camera");
        let scale = ((size.x - 16.) / bounds.width()).min((size.y - 16.) / bounds.height());
        let overview = Camera {
            center: bounds.center().to_vec2(),
            scale,
        };
        let p = ui.painter().with_clip_rect(mini);
        p.rect_filled(mini, 9., ui.visuals().window_fill);
        p.rect_stroke(
            mini,
            9.,
            ui.visuals().widgets.noninteractive.bg_stroke,
            StrokeKind::Inside,
        );
        let marker = CELL * scale * 0.58;
        // When the entire marker is smaller than the rounded diameter,
        // batch quads instead of tessellating every corner independently.
        let density = p.pixels_per_point();
        let snapped_size = (marker * density).round().max(Vec2::splat(1.)) / density;
        let mut dense = (marker.max_elem() <= 6.).then(|| {
            let mut mesh = egui::Mesh::default();
            mesh.reserve_vertices(4 * sites.len());
            mesh.reserve_triangles(2 * sites.len());
            mesh
        });
        let attention = ui.visuals().warn_fg_color.gamma_multiply(0.62);
        let open = ui.visuals().hyperlink_color.gamma_multiply(0.62);
        let saved = ui.visuals().weak_text_color().gamma_multiply(0.62);
        for site in sites {
            let color = if site.items.iter().any(|item| item.status.needs_attention()) {
                attention
            } else if site.work.is_some() {
                open
            } else {
                saved
            };
            let center = overview.screen(mini, site.position);
            if let Some(mesh) = &mut dense {
                // Snap once at the top left. Rounding opposite edges separately
                // can hide a one-pixel marker or make adjacent rows merge.
                let min = ((center - snapped_size * 0.5) * density).round() / density;
                mesh.add_colored_rect(Rect::from_min_size(min, snapped_size), color);
            } else {
                p.rect_filled(Rect::from_center_size(center, marker), 3., color);
            }
        }
        if let Some(mesh) = dense {
            p.add(egui::Shape::mesh(mesh));
        }
        let viewport = Rect::from_center_size(
            overview.screen(mini, self.state.camera.center),
            rect.size() * scale / self.state.camera.scale,
        );
        p.rect_stroke(
            viewport,
            2.,
            Stroke::new(1.3, ui.visuals().hyperlink_color),
            StrokeKind::Inside,
        );
        if (response.clicked() || response.dragged())
            && let Some(point) = response.interact_pointer_pos()
        {
            self.state.camera.center = overview.world(mini, point);
            self.changed();
        }
    }
}

fn assign_slots<'a>(
    slots: &mut Vec<Option<String>>,
    keys: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    let mut changed = slots.len() != 12;
    slots.resize(12, None);
    for slot in slots.iter_mut() {
        if slot
            .as_ref()
            .is_some_and(|key| !keys.clone().any(|k| k == key))
        {
            *slot = None;
            changed = true;
        }
    }
    for key in keys {
        if !slots.iter().any(|s| s.as_deref() == Some(key))
            && let Some(slot) = slots.iter_mut().find(|s| s.is_none())
        {
            *slot = Some(key.to_owned());
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_pages_partition_uneven_sources_without_scanning_the_prefix() {
        for (left, right) in [(17, 28), (0, 28), (26, 0), (10_000, 10_001), (14, 5)] {
            let mut all = Vec::new();
            for first in (0..left + right).step_by(PAGE_SIZE) {
                let page = columns(first, left, right, |i| i, |i| left + i);
                assert!(page.len() <= PAGE_SIZE);
                if first == 0 && left >= 6 && right >= 6 {
                    assert_eq!(page[..6], [0, 1, 2, 3, 4, 5]);
                    assert_eq!(page[6], left);
                }
                all.extend(page);
            }
            all.sort_unstable();
            assert_eq!(all, (0..left + right).collect::<Vec<_>>());
        }
        let excluded = [0, 2, 3, 5, 9998];
        let expected = (0..10_000)
            .filter(|i| !excluded.contains(i))
            .collect::<Vec<_>>();
        for (i, original) in expected.into_iter().enumerate() {
            assert_eq!(saved_index(i, &excluded), original);
        }
    }

    #[test]
    fn later_graph_pages_rebase_only_visible_links() {
        for page in [1, 2] {
            let mut nodes = DetailPage::new(page);
            for i in 0..26 {
                nodes.push(|| i);
            }
            assert_eq!(nodes.edge(page * 12, page * 12 + 1), Some((0, 1)));
            assert_eq!(nodes.edge(11, 12), None);
            assert_eq!(nodes.edge(23, 24), None);
            assert_eq!(nodes.edge(25, 26), None);
        }
    }

    #[test]
    fn focused_detail_moves_with_repeats_without_leaving_its_project_or_losing_focus() {
        let ctx = egui::Context::default();
        let mut map = Map::default();
        map.state.camera.scale = 2.;
        map.selected = Some("a".into());
        let mut frame = |events| {
            let mut focused = false;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    for (name, x) in [("file", 50.), ("thread", 240.)] {
                        let rect = Rect::from_min_size(egui::pos2(x, 50.), vec2(90., 40.));
                        let r = Map::movable(ui, name, rect, name);
                        if name == "file" {
                            if map.state.positions.is_empty() {
                                r.request_focus();
                            }
                            focused = r.has_focus();
                        }
                        let point = map.state.positions.get(name).copied().unwrap_or(Vec2::ZERO);
                        map.nudge(
                            ui,
                            &r,
                            std::path::Path::new("b"),
                            name,
                            point,
                            Some(vec2(14., 12.)),
                        );
                    }
                },
            )
            .drop_without_applying_deltas();
            (focused, map.state.positions.clone())
        };
        let arrow = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(vec![]);
        let right = arrow(Key::ArrowRight, Modifiers::SHIFT);
        let (_, first) = frame(vec![right.clone(), right.clone()]);
        assert_eq!(first["file"], vec2(12., 0.));
        assert!(frame(vec![]).0);
        let (focused, edge) = frame(vec![right]);
        assert!(focused);
        assert_eq!(edge["file"], vec2(14., 0.));
        let (_, back) = frame(vec![arrow(Key::ArrowLeft, Modifiers::SHIFT)]);
        assert_eq!(back["file"], vec2(8., 0.));
        assert_eq!(back.len(), 1);
        assert_eq!(frame(vec![arrow(Key::ArrowRight, Modifiers::NONE)]).1, back);
        assert!(!frame(vec![]).0);
        assert_eq!(map.selected, Some("b".into()));
    }

    #[test]
    fn fit_contains_all_outer_cells_and_reopens_at_the_same_scale() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let mut map = Map::default();
        let mut placement = None;
        let mut bounds = Rect::NOTHING;
        for i in 0..1000 {
            let position = map.place(&i.to_string(), &mut placement);
            bounds = bounds.union(Rect::from_center_size(position.to_pos2(), CELL));
        }
        let rect = Rect::from_min_size(egui::pos2(16., 182.), vec2(1288., 612.));
        let camera = Camera::fit(rect.size(), bounds);
        assert!(camera.scale < 0.12);
        for corner in [bounds.min, bounds.max] {
            assert!(
                rect.shrink(7.)
                    .contains(camera.screen(rect, corner.to_vec2()))
            );
        }
        map.state.camera = camera;
        map.state
            .write(&home.path().join("navigation/atlas.json"))?;
        let (_, reloaded) = storage::Store::open(home.path())?;
        assert!(reloaded.camera == camera);
        assert_eq!(reloaded.positions.len(), 1000);
        Ok(())
    }

    #[test]
    fn catalog_placement_survives_unregister_rename_and_replacement() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = qt_core::AgentHome::new(tmp.path().join("home"));
        let store = ProjectStore::new(&home);
        let root = tmp.path().canonicalize()?;
        let path = root.join("story");
        let other = root.join("other");
        let moved = root.join("moved");
        std::fs::create_dir(&path)?;
        std::fs::create_dir(&other)?;
        let mut map = Map::default();
        let register = |path: &std::path::Path, map: &mut Map| -> anyhow::Result<_> {
            store.add(path)?;
            let catalog = store.catalog();
            Ok(map.place_project(path, catalog.identities.get(path), &mut None))
        };
        let (id, _) = register(&path, &mut map)?;
        let placed = vec2(-234., 170.);
        map.state.positions.insert(id.clone(), placed);
        let neighbour = register(&other, &mut map)?;
        store.remove(&path)?;
        let removed = store.catalog();
        assert!(!removed.identities.contains_key(&path));
        assert_eq!(register(&path, &mut map)?, (id.clone(), placed));
        std::fs::rename(&path, &moved)?;
        let relocated = register(&moved, &mut map)?;
        if relocated.0 == id {
            // A verified move retains the same id. Some platforms cannot
            // prove the move and intentionally assign a fresh association.
            assert_eq!(relocated.1, placed);
            assert!(!store.catalog().matches_workspace(&path, Some(&id)));
            std::fs::create_dir(&path)?;
            let replacement = register(&path, &mut map)?;
            assert_ne!(replacement.0, id);
            assert_ne!(replacement.1, placed);
        } else {
            assert_ne!(relocated.1, placed);
        }
        assert_eq!(neighbour, register(&other, &mut map)?);
        Ok(())
    }

    #[test]
    fn bulk_placement_respects_dragged_neighbours_and_survives_reordering() {
        let mut map = Map::default();
        let moved = CELL * 0.5;
        map.state.positions.insert("path:/project".into(), moved);
        map.state
            .positions
            .insert("node/file".into(), vec2(-1., 0.) * CELL);
        let mut batch = None;
        let positions: Vec<_> = (0..1000)
            .map(|i| map.place(&i.to_string(), &mut batch))
            .collect();
        assert_eq!(positions[0], vec2(-1., 0.) * CELL);
        let mut seen = HashSet::new();
        for (i, pos) in positions.iter().enumerate().rev() {
            assert!(seen.insert((pos.x as i32, pos.y as i32)));
            assert!(((*pos - moved) / CELL).abs().max_elem() >= 0.85);
            assert_eq!(map.place(&i.to_string(), &mut None), *pos);
        }
        assert_eq!(map.state.positions["path:/project"], moved);
    }

    #[test]
    fn press_during_camera_motion_captures_the_last_painted_project() {
        let ctx = egui::Context::default();
        let mut viewport = crate::viewport::Viewport::default();
        let mut map = Map::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 500.));
        let first = Project::new("first".into());
        let next = Project::new("next".into());
        map.transition = Some(viewport.move_camera((Vec2::ZERO, 1.), (vec2(420., 0.), 1.)));
        let press = rect.center();
        let mut frame = |ms, events| {
            viewport.begin(std::time::Duration::from_millis(ms));
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    map.advance_camera(ui, &mut viewport, false);
                    let mut scene = grid(ui, rect, map.state.camera);
                    let mut cards = Cards::new(ui, &map, &viewport, &scene);
                    for (project, x) in [(&first, 0.), (&next, 364.)] {
                        let site = Site {
                            project,
                            key: project.name.clone(),
                            position: vec2(x, 0.),
                            work: None,
                            items: vec![],
                        };
                        map.site(ui, &site, &mut scene, &mut cards);
                    }
                    cards.dispatch(ui, &mut map, &mut None, &mut Activity::default());
                },
            )
            .drop_without_applying_deltas();
        };
        frame(0, vec![egui::Event::PointerMoved(press)]);
        frame(
            110,
            vec![egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(125, vec![egui::Event::PointerMoved(press + vec2(28., 7.))]);
        assert_eq!(map.selected.as_ref(), Some(&first.path));
        assert_eq!(map.state.positions.get("first"), Some(&vec2(28., 7.)));
        assert!(!map.state.positions.contains_key("next"));
        assert!(map.transition.is_none());
    }

    #[test]
    fn reordering_and_replacing_files_preserves_surviving_locations() {
        let mut slots = Vec::new();
        assign_slots(&mut slots, ["a", "b", "c"].into_iter());
        assert!(!assign_slots(&mut slots, ["c", "b", "a"].into_iter()));
        assert!(assign_slots(&mut slots, ["c", "d", "a"].into_iter()));
        assert_eq!(slots[0].as_deref(), Some("a"));
        assert_eq!(slots[1].as_deref(), Some("d"));
        assert_eq!(slots[2].as_deref(), Some("c"));
    }

    #[test]
    fn zoom_keeps_pointer_over_same_world_point_at_both_limits() {
        let rect = Rect::from_min_size(egui::pos2(73., 120.), vec2(700., 430.));
        let pointer = egui::pos2(520., 300.);
        let mut camera = Camera::default();
        let target = camera.world(rect, pointer);
        for factor in [100., 0.001, 2., 5.] {
            camera.zoom(rect, pointer, factor);
            assert!(camera.screen(rect, target).distance(pointer) < 0.001);
        }
    }
}
