//! GPUI's dock owns pane arrangement, tabs and split sizes. The project
//! workspace remains the owner of file buffers, drafts and conversations.

use gpui_kit::component::dock::{
    BasePanel, DockArea, DockLayout, DockSkin, Panel, PanelEvent, PanelId, PanelStyle, panel_handle,
};
use gpui_kit::*;

use super::Workspace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Files,
    Editor,
    Agent,
}

impl Pane {
    fn title(self) -> &'static str {
        match self {
            Self::Files => "Explorer",
            Self::Editor => "Editor",
            Self::Agent => "Assistant",
        }
    }
}

struct DockPanel {
    pane: Pane,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    _workspace_updates: Subscription,
}

impl Focusable for DockPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<PanelEvent> for DockPanel {}

impl BasePanel for DockPanel {
    fn panel_name(&self) -> &'static str {
        self.pane.title()
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DockPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.pane.title()
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for DockPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.pane;
        let body = self.workspace.update(cx, |workspace, cx| match pane {
            Pane::Files => workspace.render_project_files(cx).into_any_element(),
            Pane::Editor => workspace.render_code_editor(cx).into_any_element(),
            Pane::Agent => workspace.render_agent_panel(true, cx).into_any_element(),
        });
        div()
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .children(body.ok())
    }
}

pub(super) struct ProjectDock {
    pub area: Entity<DockArea>,
    pub editor_area: Entity<DockArea>,
    files: Entity<DockPanel>,
    editor: Entity<DockPanel>,
    agent: Entity<DockPanel>,
    editor_files: Entity<DockPanel>,
    editor_buffer: Entity<DockPanel>,
}

impl ProjectDock {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let workspace = cx.entity();
        let mut panel = |pane| {
            cx.new(|cx| DockPanel {
                pane,
                workspace: workspace.downgrade(),
                focus: cx.focus_handle(),
                _workspace_updates: cx.observe(&workspace, |_, _, cx| cx.notify()),
            })
        };
        let files = panel(Pane::Files);
        let editor = panel(Pane::Editor);
        let agent = panel(Pane::Agent);
        // A panel belongs to one DockArea. Editor view needs independent
        // entities because it uses a separate dock from Split view.
        let editor_files = panel(Pane::Files);
        let editor_buffer = panel(Pane::Editor);
        let (area, skin) = DockSkin::dock_area("qt-project-dock", None, window, cx);
        skin.set_panel_style(PanelStyle::TabBar, cx);
        let (editor_area, editor_skin) =
            DockSkin::dock_area("qt-project-editor-dock", None, window, cx);
        editor_skin.set_panel_style(PanelStyle::TabBar, cx);
        let dock = Self {
            area,
            editor_area,
            files,
            editor,
            agent,
            editor_files,
            editor_buffer,
        };
        dock.reset(window, cx);
        dock.reset_editor(window, cx);
        dock
    }

    pub fn reset(&self, window: &mut Window, cx: &mut App) {
        let tabs = |panel: &Entity<DockPanel>| {
            DockLayout::tabs().panel_view(panel_handle(panel.clone()), cx)
        };
        // The two side panes get practical starting sizes while the editor
        // receives all remaining space. DockLayout splits are user-resizable
        // and its tab bars also support dragging a pane to another group.
        let layout = DockLayout::h_split()
            .child(tabs(&self.files), Some(px(220.)))
            .child(tabs(&self.editor), None)
            .child(tabs(&self.agent), Some(px(360.)));
        self.area
            .update(cx, |area, cx| area.set_center(layout, window, cx));
    }

    pub fn reset_editor(&self, window: &mut Window, cx: &mut App) {
        let tabs = |panel: &Entity<DockPanel>| {
            DockLayout::tabs().panel_view(panel_handle(panel.clone()), cx)
        };
        let layout = DockLayout::h_split()
            .child(tabs(&self.editor_files), Some(px(220.)))
            .child(tabs(&self.editor_buffer), None);
        self.editor_area
            .update(cx, |area, cx| area.set_center(layout, window, cx));
    }

    pub fn show(&self, pane: Pane, window: &mut Window, cx: &mut App) {
        let id = match pane {
            Pane::Files => self.files.entity_id(),
            Pane::Editor => self.editor.entity_id(),
            Pane::Agent => self.agent.entity_id(),
        };
        self.area.update(cx, |area, cx| {
            area.select_panel(PanelId::from(id), window, cx);
        });
    }

    pub fn show_editor(&self, window: &mut Window, cx: &mut App) {
        self.editor_area.update(cx, |area, cx| {
            area.select_panel(PanelId::from(self.editor_buffer.entity_id()), window, cx);
        });
    }
}
