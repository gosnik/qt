//! Fit the standard writing columns without replacing a saved arrangement.
use super::*;
use egui_dock::{DockArea, NodePath, TabViewer};

// Half the splitter surrounds each outer panel. The centre has two.
const NAV: f32 = 180. + 5.;
const CONTENT: f32 = 440. + 10.;
const TOOLS: f32 = 240. + 5.;

fn tab_rect_id(tab: &Pane) -> egui::Id {
    egui::Id::new(("qt-dock-tab-rect", tab))
}

/// Capture the full tab rectangle, including its close button, before clipping.
pub(crate) fn measure_tab(tab: &Pane, response: &egui::Response) {
    response
        .ctx
        .data_mut(|data| data.insert_temp(tab_rect_id(tab), response.rect));
}

/// Reveal active tabs only when their group changes size or selection. Normal
/// tab-bar scrolling remains under the user's control between those events.
fn reveal_active(dock: &mut DockState<Pane>, id: egui::Id, ctx: &egui::Context) {
    let state_id = id.with("active-tab-visibility");
    let previous: Vec<(Pane, egui::Rect, f32)> =
        ctx.data_mut(|data| data.get_temp(state_id).unwrap_or_default());
    let zoom = ctx.zoom_factor();
    let mut current = Vec::new();
    for (path, node) in dock.iter_all_nodes_mut() {
        if !path.surface.is_main() {
            continue;
        }
        let Some(leaf) = node.get_leaf_mut() else {
            continue;
        };
        if leaf.collapsed || leaf.tab_bar_hidden || !leaf.rect.is_positive() {
            continue;
        }
        let Some(tab) = leaf.tabs.get(leaf.active.0) else {
            continue;
        };
        let unchanged = previous
            .iter()
            .any(|(pane, rect, scale)| pane == tab && *rect == leaf.rect && *scale == zoom);
        if !unchanged
            && let Some(tab_rect) =
                ctx.data_mut(|data| data.get_temp::<egui::Rect>(tab_rect_id(tab)))
        {
            // Match egui_dock's tab-bar margin and collapse button reservation.
            let left = leaf.rect.left() + 5. + 24.;
            let right = leaf.rect.right() - 5.;
            if right > left {
                let shift = if tab_rect.left() < left || tab_rect.width() > right - left {
                    left - tab_rect.left()
                } else if tab_rect.right() > right {
                    right - tab_rect.right()
                } else {
                    0.
                };
                let scroll = (leaf.scroll + shift).min(0.);
                if scroll != leaf.scroll {
                    leaf.scroll = scroll;
                    ctx.request_repaint();
                }
            }
        }
        current.push((tab.clone(), leaf.rect, zoom));
    }
    ctx.data_mut(|data| data.insert_temp(state_id, current));
}

fn columns(dock: &DockState<Pane>) -> Option<bool> {
    if dock.surfaces_count() != 1 {
        return None;
    }
    let tree = dock.main_surface();
    let root = NodeIndex::root();
    if tree.len() < 3 || !matches!(tree[root], Node::Horizontal(_)) {
        return None;
    }
    let has = |index: NodeIndex, pane| {
        tree.iter()
            .nth(index.0)
            .and_then(Node::get_leaf)
            .is_some_and(|leaf| !leaf.collapsed && leaf.tabs.contains(&pane))
    };
    if !has(root.left(), Pane::Explorer) {
        return None;
    }
    let main = root.right();
    if has(main, Pane::Editor) {
        return Some(false);
    }
    (matches!(tree[main], Node::Horizontal(_))
        && has(main.left(), Pane::Editor)
        && has(main.right(), Pane::Assistant))
    .then_some(true)
}

fn peek(
    dock: &mut DockState<Pane>,
    id: egui::Id,
    ui: &mut egui::Ui,
    viewer: &mut impl TabViewer<Tab = Pane>,
) {
    let current = dock
        .find_active_focused()
        .map(|(_, pane)| pane.clone())
        .or_else(|| {
            let editor = dock.find_tab(&Pane::Editor)?;
            let leaf = dock[editor.surface][editor.node].get_leaf()?;
            leaf.tabs.get(leaf.active.0).cloned()
        });
    let mut tabs: Vec<_> = dock.iter_all_tabs().map(|(_, pane)| pane.clone()).collect();
    tabs.sort_by_key(|p| match p {
        Pane::Editor => 0,
        Pane::Explorer => 1,
        Pane::Assistant => 2,
        _ => 3,
    });
    let mut compact = DockState::new(tabs);
    if let Some(path) = current.as_ref().and_then(|p| compact.find_tab(p)) {
        let _ = compact.set_active_tab(path);
    }
    DockArea::new(&mut compact)
        .id(id.with("peek"))
        .style(style(ui))
        .draggable_tabs(false)
        .show_close_buttons(false)
        .tab_context_menus(false)
        .show_leaf_collapse_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_inside(ui, viewer);
    if let Some(leaf) = compact
        .main_surface()
        .iter()
        .next()
        .and_then(Node::get_leaf)
        && let Some(selected) = leaf.tabs.get(leaf.active.0)
        && current.as_ref() != Some(selected)
        && let Some(path) = dock.find_tab(selected)
    {
        let _ = dock.set_active_tab(path);
        dock.set_focused_node_and_surface(NodePath::new(path.surface, path.node));
        ui.ctx().request_repaint();
    }
}

pub(crate) fn show(
    dock: &mut DockState<Pane>,
    writing: bool,
    id: egui::Id,
    ui: &mut egui::Ui,
    viewer: &mut impl TabViewer<Tab = Pane>,
) {
    let mut adjusted = Vec::new();
    if let Some(tools) = writing.then(|| columns(dock)).flatten() {
        // Leave room for the dock frame and separators.
        let width = ui.available_width() - 24.;
        let right = if tools { TOOLS } else { 0. };
        if width < NAV + CONTENT + right {
            ui.ctx().data_mut(|data| {
                data.remove::<Vec<(Pane, egui::Rect, f32)>>(id.with("active-tab-visibility"));
            });
            return peek(dock, id, ui, viewer);
        }
        let root = NodeIndex::root();
        let mut fit = |node, min: f32, max: f32| {
            let Node::Horizontal(split) = &mut dock.main_surface_mut()[node] else {
                return min;
            };
            let old = split.fraction;
            split.fraction = old.clamp(min, max.max(min));
            if old != split.fraction {
                adjusted.push((node, old, split.fraction));
            }
            split.fraction
        };
        let left = fit(root, NAV / width, 1. - (CONTENT + right) / width);
        if tools {
            let remaining = width * (1. - left);
            fit(root.right(), CONTENT / remaining, 1. - TOOLS / remaining);
        }
    }
    DockArea::new(&mut *dock)
        .id(id)
        .style(style(ui))
        .show_leaf_close_all_buttons(false)
        .show_inside(ui, viewer);
    reveal_active(dock, id, ui.ctx());
    // A window resize is temporary. Keep deliberate splitter drags and redocking.
    for (index, old, fitted) in adjusted {
        if let Some(Node::Horizontal(split)) = dock.main_surface_mut().iter_mut().nth(index.0)
            && split.fraction == fitted
        {
            split.fraction = old;
        }
    }
}
