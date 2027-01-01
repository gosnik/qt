//! The dock retains its original tab and serializes it normally. Only the live
//! renderer moves to the second window. Reopening always starts on one screen.
use super::*;

#[derive(Default)]
pub(super) struct Detached {
    owner: Option<(PathBuf, Preset, Option<String>)>,
    pane: Option<Pane>,
    context: Option<egui::Context>,
    last_pass: Option<u64>,
    initialized: bool,
    blocked: bool,
    clients: Option<[egui::Rect; 2]>,
    measured: Option<std::time::Instant>,
    target: Option<(egui::Rect, egui::LayerId)>,
    tabs: Vec<(Pane, egui::Rect, egui::LayerId)>,
    hovered_tab: Option<Pane>,
    dragging: bool,
    over_target: bool,
}

impl Desktop {
    pub fn detached_title(&self) -> Option<String> {
        let pane = self.detached.pane.as_ref()?;
        let project = &self.work[self.current];
        self.detached
            .belongs(project)
            .then(|| format!("qt — {} · {}", pane.title(), project.name))
    }

    pub fn reattach(&mut self) {
        self.detached = Detached::default();
    }

    pub fn set_secondary(
        &mut self,
        context: Option<egui::Context>,
        measure: impl FnOnce() -> Option<[egui::Rect; 2]>,
    ) {
        // Native geometry can require synchronous compositor round trips.
        // Recheck every drag frame (including release), not every keystroke.
        let panel = &mut self.detached;
        if context.is_none() {
            panel.clients = None;
            panel.measured = None;
        } else if panel.dragging
            || panel
                .measured
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1))
        {
            panel.clients = measure();
            panel.measured = Some(std::time::Instant::now());
        }
        if panel.clients.is_none() {
            panel.cancel_drag();
        }
        self.detached.context = context;
    }

    pub(super) fn check_detached(&mut self) {
        if self.detached.pane.is_none() {
            return;
        }
        let project = &mut self.work[self.current];
        if !matches!(self.history.current(), Page::Thread(..))
            || !self.detached.belongs(project)
            || self
                .detached
                .pane
                .as_ref()
                .is_some_and(|p| project.layouts.tree().find_tab(p).is_none())
        {
            self.reattach();
        } else {
            self.detached.blocked = self.confirm
                || self.folder.is_some()
                || self.palette.is_open()
                || project.services.needs_input()
                || project.files.comparison_pending()
                || self.loading.is_some();
        }
    }
}

impl Detached {
    fn belongs(&self, project: &Workspace) -> bool {
        self.owner.as_ref().is_some_and(|(root, preset, custom)| {
            *root == project.root
                && *preset == project.layouts.selected
                && *custom == project.layouts.selected_custom
        })
    }

    pub(super) const PANELS: [Pane; 3] = [Pane::Explorer, Pane::Threads, Pane::Assistant];

    pub(super) fn pane(&self) -> Option<&Pane> {
        self.pane.as_ref()
    }

    pub(super) fn open(&mut self, pane: Pane) {
        if self.pane.is_none() && Self::PANELS.contains(&pane) {
            self.cancel_drag();
            self.pane = Some(pane);
            self.initialized = false;
            self.last_pass = None;
        }
    }

    pub(super) fn shows(&self, pane: &Pane) -> bool {
        self.pane.as_ref() == Some(pane)
    }

    pub(super) fn owner(&mut self, project: &Workspace) {
        // Only the slot actually painted in this pass can accept a drop.
        self.target = None;
        self.tabs.clear();
        if !self.belongs(project) {
            *self = Self {
                owner: Some((
                    project.root.clone(),
                    project.layouts.selected,
                    project.layouts.selected_custom.clone(),
                )),
                ..Default::default()
            };
        }
    }

    pub(super) fn menu(&mut self, ui: &mut egui::Ui, pane: &Pane) {
        if !Self::PANELS.contains(pane) {
            return;
        }
        if self.shows(pane) {
            if ui.button("Dock back here").clicked() {
                self.pane = None;
                ui.close();
            }
        } else if self.pane.is_none() && ui.button("Open in separate window").clicked() {
            self.open(pane.clone());
            ui.ctx().request_repaint();
            ui.close();
        }
    }

    pub(super) fn tab_target(&mut self, pane: &Pane, response: &egui::Response) {
        if self.pane.is_none()
            || self.clients.is_none()
            || self.blocked
            || !response.enabled()
            || !response.interact_rect.is_positive()
        {
            return;
        }
        let rect = response.interact_rect;
        self.tabs.push((pane.clone(), rect, response.layer_id));
        if self.dragging && self.hovered_tab.as_ref() == Some(pane) {
            let painter = response.ctx.layer_painter(response.layer_id);
            let accent = response.ctx.global_style().visuals.selection.stroke.color;
            painter.rect_filled(rect, 4., accent.gamma_multiply(0.24));
            painter.rect_stroke(
                rect,
                4.,
                egui::Stroke::new(2., accent),
                egui::StrokeKind::Inside,
            );
        }
    }

    pub(super) fn placeholder(&mut self, ui: &mut egui::Ui, pane: &Pane) -> bool {
        if !self.shows(pane) {
            return false;
        }
        if let Some([primary, _]) = self.clients {
            let slot = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            let physical = egui::Rect::from_min_max(
                primary.min + slot.min.to_vec2() * ui.ctx().pixels_per_point(),
                primary.min + slot.max.to_vec2() * ui.ctx().pixels_per_point(),
            )
            .intersect(primary);
            if slot.is_positive() && physical.is_positive() && ui.is_enabled() && !self.blocked {
                self.target = Some((physical, ui.layer_id()));
                if self.dragging {
                    let accent = ui.visuals().selection.stroke.color;
                    ui.painter().rect_stroke(
                        slot.shrink(2.),
                        6.,
                        egui::Stroke::new(if self.over_target { 3. } else { 1. }, accent),
                        egui::StrokeKind::Inside,
                    );
                    if self.over_target {
                        ui.painter()
                            .rect_filled(slot.shrink(3.), 6., accent.gamma_multiply(0.12));
                    }
                }
            }
        }
        egui::Frame::NONE.inner_margin(9.).show(ui, |ui| {
            ui.weak(format!("{} is in a separate window.", pane.title()));
            if ui.button("Dock back here").clicked() {
                self.pane = None;
                ui.ctx().request_repaint();
            }
        });
        true
    }

    fn cancel_drag(&mut self) {
        self.dragging = false;
        self.over_target = false;
        self.hovered_tab = None;
    }

    pub(super) fn drag_handle(
        &mut self,
        ui: &mut egui::Ui,
        primary: &egui::Context,
        tree: &mut egui_dock::DockState<Pane>,
    ) -> bool {
        let Some([main, client]) = self.clients else {
            return false;
        };
        let response = ui
            .add_enabled(
                self.target.is_some() || !self.tabs.is_empty(),
                egui::Label::new("Drag to dock").sense(egui::Sense::drag()),
            )
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text(
                "Drag onto any tab in the main window or the original panel. Escape cancels.",
            );
        let button = egui::PointerButton::Primary;
        if response.drag_started_by(button) {
            self.dragging = true;
            primary.request_repaint();
        }
        if !self.dragging {
            return false;
        }
        if (self.target.is_none() && self.tabs.is_empty())
            || ui.input(|i| !i.focused || i.key_pressed(egui::Key::Escape))
            || primary.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.cancel_drag();
            primary.request_repaint();
            return false;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let (position, released, down) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
            )
        });
        let previous = (self.over_target, self.hovered_tab.take());
        self.over_target = false;
        if let Some(pos) = position {
            let screen = client.min + pos.to_vec2() * ui.ctx().pixels_per_point();
            if !client.contains(screen) && main.contains(screen) {
                let local = ((screen - main.min) / primary.pixels_per_point()).to_pos2();
                let layer = primary.layer_id_at(local);
                self.hovered_tab = self
                    .tabs
                    .iter()
                    .find(|(_, rect, id)| Some(*id) == layer && rect.contains(local))
                    .map(|(tab, _, _)| tab.clone());
                self.over_target = self.hovered_tab.is_none()
                    && self
                        .target
                        .is_some_and(|(slot, id)| Some(id) == layer && slot.contains(screen));
            }
        }
        if previous.0 != self.over_target || previous.1 != self.hovered_tab || released || !down {
            primary.request_repaint();
        }
        if released || !down {
            let original = self.over_target;
            let destination = self.hovered_tab.take();
            self.cancel_drag();
            if !released || !response.drag_stopped_by(button) {
                return false;
            }
            if original {
                return true;
            }
            // Resolve both identities after the dock pass. Moving the last tab
            // out of a leaf can renumber nodes, so look up focus again.
            let Some(pane) = self.pane.as_ref() else {
                return false;
            };
            let Some(src) = tree.find_tab(pane) else {
                return false;
            };
            let Some(dst) = destination.and_then(|tab| tree.find_tab(&tab)) else {
                return false;
            };
            if src.node_path() != dst.node_path() {
                tree.move_tab(
                    src,
                    egui_dock::TabDestination::Node(dst.node_path(), egui_dock::TabInsert::Append),
                );
            }
            if let Some(path) = tree.find_tab(pane) {
                let _ = tree.set_active_tab(path);
                tree.set_focused_node_and_surface(path.node_path());
            }
            return true;
        }
        false
    }

    // Unscheduled bevy_egui contexts have one pass even if egui discards
    // and repeats the primary pass while measuring a new dock layout.
    pub(super) fn begin(&mut self, primary: &egui::Context) -> Option<(egui::Ui, Pane)> {
        let pane = self.pane.clone()?;
        let ctx = self.context.as_ref()?;
        let pass = ctx.cumulative_pass_nr();
        if self.last_pass == Some(pass) {
            return None;
        }
        self.last_pass = Some(pass);
        if !self.initialized {
            ctx.set_fonts(primary.fonts(|fonts| fonts.definitions().clone()));
            self.initialized = true;
        }
        ctx.set_zoom_factor(primary.zoom_factor());
        ctx.set_global_style(primary.global_style());
        let mut root = egui::Ui::new(
            ctx.clone(),
            "separate-pane".into(),
            egui::UiBuilder::new()
                .layer_id(egui::LayerId::background())
                .max_rect(ctx.viewport_rect()),
        );
        // Disabled widgets can still consume shortcuts directly from their
        // context. Do not dispatch pane input while the primary owns a dialog.
        if self.blocked || primary.memory(|m| m.top_modal_layer().is_some()) {
            self.cancel_drag();
            egui::CentralPanel::default().show(&mut root, |ui| {
                ui.strong(pane.title());
                ui.weak("Finish the current action in the main window to continue.");
            });
            return None;
        }
        Some((root, pane))
    }
}
