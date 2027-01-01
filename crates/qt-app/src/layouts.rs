//! A separate egui_dock tree per project and preset. The tabs are handles:
//! moving a pane never moves ownership of a buffer, draft or runtime.
pub(crate) mod responsive;
use crate::views::Kind;
use egui_dock::{DockState, Node, NodeIndex, Surface};
use qt_core::{Engine, projects::ProjectStore};
use qt_runtime::qt_extensions::workbench::script::{self, SurfaceKind};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Explorer,
    Threads,
    Compass,
    Editor,
    Assistant,
    Settings,
    Services,
    Manuscript,
    Projects,
    Memory,
    Index,
    Mcp,
    Models,
    Workers,
    Kinematics,
    View(Kind, u32),
    Missing(String),
}

impl Pane {
    /// Graphs and standalone host panels share menu, inspector and Combined IDs.
    /// Manuscript tools retain their own preset placement and opening actions.
    pub fn contributions(reg: &script::Registration) -> impl Iterator<Item = (Self, &str, &str)> {
        reg.views
            .iter()
            .map(|v| {
                (
                    Self::Missing(format!("plugin:{}", v.id)),
                    v.title.as_str(),
                    v.id.as_str(),
                )
            })
            .chain(
                reg.surfaces
                    .iter()
                    .filter(|v| {
                        matches!(
                            v.kind,
                            SurfaceKind::Execution
                                | SurfaceKind::Workflow
                                | SurfaceKind::Publisher
                                | SurfaceKind::Sound
                                | SurfaceKind::Instagram
                                | SurfaceKind::Mesh
                                | SurfaceKind::Reference
                                | SurfaceKind::Simulation
                                | SurfaceKind::Telemetry
                                | SurfaceKind::Workers
                        )
                    })
                    .map(|v| {
                        (
                            Self::Missing(format!("surface:{}", v.id)),
                            v.title.as_str(),
                            v.id.as_str(),
                        )
                    }),
            )
    }

    pub fn package_surface<'a>(
        &self,
        surfaces: &'a [script::Surface],
    ) -> Option<&'a script::Surface> {
        let Self::Missing(key) = self else {
            return None;
        };
        let id = key.strip_prefix("surface:")?;
        surfaces.iter().find(|surface| surface.id == id)
    }
}

impl Serialize for Pane {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let identifier = match self {
            Self::Explorer => "Explorer",
            Self::Threads => "Threads",
            Self::Compass => "Compass",
            Self::Editor => "Editor",
            Self::Assistant => "Assistant",
            Self::Settings => "Settings",
            Self::Services => "Services",
            Self::Manuscript => "Manuscript",
            Self::Projects => "Projects",
            Self::Memory => "Memory",
            Self::Index => "Index",
            Self::Mcp => "Mcp",
            Self::Models => "Models",
            Self::Workers => "Workers",
            Self::Kinematics => "Kinematics",
            Self::View(kind, index) => return kind.key(*index).serialize(serializer),
            Self::Missing(name) => name,
        };
        identifier.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Pane {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "Explorer" | "Navigator" => Self::Explorer,
            "Threads" => Self::Threads,
            "Compass" => Self::Compass,
            "Editor" => Self::Editor,
            "Assistant" | "Companion" => Self::Assistant,
            "Settings" => Self::Settings,
            "Services" => Self::Services,
            "Manuscript" => Self::Manuscript,
            "Projects" => Self::Projects,
            "Memory" => Self::Memory,
            "Index" => Self::Index,
            "Mcp" => Self::Mcp,
            "Models" => Self::Models,
            "Workers" => Self::Workers,
            "Kinematics" => Self::Kinematics,
            _ => Kind::parse(&name).unwrap_or(Self::Missing(name)),
        })
    }
}

impl Pane {
    pub const GRAPH: Self = Self::View(Kind::Graph, 1);
    pub const ALL: [Self; 19] = [
        Self::Explorer,
        Self::Threads,
        Self::Compass,
        Self::Editor,
        Self::Assistant,
        Self::Settings,
        Self::Services,
        Self::Manuscript,
        Self::Projects,
        Self::Memory,
        Self::Index,
        Self::Mcp,
        Self::Models,
        Self::Workers,
        Self::Kinematics,
        Self::GRAPH,
        Self::View(Kind::Timeline, 1),
        Self::View(Kind::Canvas, 1),
        Self::View(Kind::Reference, 1),
    ];
    pub fn title(&self) -> &str {
        match self {
            Self::Explorer => "Navigator",
            Self::Threads => "Threads",
            Self::Editor => "Editor",
            Self::Assistant => "Companion",
            Self::Settings => "Settings",
            Self::Services => "Services",
            Self::Manuscript => "Manuscript tools",
            Self::Projects => "Project settings",
            Self::Compass => "Project Compass",
            Self::Memory => "Memory",
            Self::Index => "Index",
            Self::Mcp => "MCP",
            Self::Models => "Local models",
            Self::Workers => "Subagents",
            Self::Kinematics => "Kinematics",
            Self::View(kind, _) => kind.title(),
            Self::Missing(name) => name,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Develop,
    Write,
    Plan,
    Research,
    Review,
    Focus,
    Explore,
    Timeline,
}

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Develop,
        Self::Write,
        Self::Plan,
        Self::Research,
        Self::Review,
        Self::Focus,
        Self::Explore,
        Self::Timeline,
    ];
    /// Presentation name used by the layout picker. Serialized preset IDs
    /// remain stable so existing per-project trees continue to load intact.
    pub fn label(self) -> &'static str {
        match self {
            Self::Write => "Compose",
            Self::Develop => "Develop",
            Self::Plan => "Plan",
            Self::Explore => "Explore",
            Self::Timeline => "Timeline",
            Self::Research => "Research",
            Self::Review => "Review",
            Self::Focus => "Focus",
        }
    }
    fn build(self) -> DockState<Pane> {
        use Pane::*;
        let mut state = DockState::new(vec![Editor]);
        let tree = state.main_surface_mut();
        let root = NodeIndex::root();
        match self {
            Self::Develop => {
                let [main, _] = tree.split_left(root, 0.2, vec![Explorer, Threads]);
                tree.split_right(main, 0.63, vec![Assistant]);
            }
            Self::Write => {
                let [main, _] = tree.split_left(root, 0.19, vec![Explorer, Threads]);
                tree.split_right(main, 0.716, vec![Assistant, Manuscript]);
            }
            Self::Plan => {
                let [main, _] = tree.split_left(root, 0.43, vec![Explorer, Threads]);
                tree.split_right(main, 0.58, vec![Assistant]);
            }
            Self::Research => {
                let [main, _] = tree.split_left(root, 0.26, vec![Explorer, Threads, Services]);
                tree.split_below(main, 0.55, vec![Assistant]);
            }
            Self::Review => {
                let [main, _] = tree.split_right(root, 0.58, vec![Assistant, Settings]);
                tree.split_below(main, 0.7, vec![Explorer, Threads]);
            }
            Self::Focus => {}
            Self::Explore => {
                let [main, _] = tree.split_left(root, 0.28, vec![Explorer, Compass]);
                tree.split_right(main, 0.64, vec![Assistant]);
            }
            Self::Timeline => {
                let [main, _] = tree.split_left(root, 0.24, vec![Explorer, Threads]);
                tree.split_below(main, 0.62, vec![View(Kind::Timeline, 1)]);
                tree.split_right(main, 0.68, vec![Assistant, Manuscript]);
            }
        }
        state
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ActivityShortcut {
    F2,
    F3,
    #[default]
    F4,
    #[serde(other)]
    Off,
}

impl ActivityShortcut {
    pub fn key(self) -> Option<egui::Key> {
        match self {
            Self::F2 => Some(egui::Key::F2),
            Self::F3 => Some(egui::Key::F3),
            Self::F4 => Some(egui::Key::F4),
            Self::Off => None,
        }
    }

    pub fn menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Activity shortcut", |ui| {
            for option in [Self::F2, Self::F3, Self::F4, Self::Off] {
                let label = option.key().map_or("Off", egui::Key::name);
                if ui.radio_value(self, option, label).clicked() {
                    ui.close();
                }
            }
        });
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct FocusReturn {
    preset: Preset,
    custom: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Layouts {
    #[serde(skip)]
    pub window_inset: egui::epaint::MarginF32,
    pub selected: Preset,
    #[serde(skip)]
    writing_surfaces: Vec<script::Surface>,
    #[serde(skip)]
    story_view: Option<String>,
    trees: BTreeMap<Preset, DockState<Pane>>,
    #[serde(default)]
    custom: BTreeMap<String, DockState<Pane>>,
    #[serde(default)]
    pub selected_custom: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus_return: Option<FocusReturn>,
    #[serde(default)]
    pub views: crate::views::Saved,
    pub light: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub blink_caret: bool,
    #[serde(default)]
    pub activity_shortcut: ActivityShortcut,
    #[serde(default)]
    pub writing: Option<bool>,
    #[serde(default)]
    pub activity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recently_closed: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_pin: Option<PathBuf>,
    // Older versions coupled Write to fiction assistance. Migrate that
    // restriction once, then restore it independently of presentation.
    #[serde(default)]
    pub fiction_assistant: Option<bool>,
    #[serde(skip)]
    pub file: Option<PathBuf>,
}

fn valid(tree: &DockState<Pane>) -> bool {
    let mut tabs = HashSet::new();
    if !matches!(tree.iter_surfaces().next(), Some(Surface::Main(_))) {
        return false;
    }
    for surface in tree.iter_surfaces() {
        let Some(nodes) = surface.node_tree() else {
            continue;
        };
        if nodes
            .focused_leaf()
            .is_some_and(|index| index.0 >= nodes.len() || !nodes[index].is_leaf())
        {
            return false;
        }
        if nodes.len() > 256 {
            return false;
        }
        for (i, node) in nodes.iter().enumerate() {
            if i > 0 {
                let parent = &nodes[NodeIndex((i - 1) / 2)];
                let child_required = matches!(parent, Node::Horizontal(_) | Node::Vertical(_));
                if child_required == matches!(node, Node::Empty) {
                    return false;
                }
            }
            match node {
                Node::Empty => continue,
                Node::Leaf(leaf) => {
                    if leaf.active.0 >= leaf.tabs.len()
                        || !leaf.tabs.iter().all(|t| tabs.insert(t.clone()))
                    {
                        return false;
                    }
                }
                Node::Horizontal(split) | Node::Vertical(split) => {
                    if !(0.0..=1.0).contains(&split.fraction) || i * 2 + 2 >= nodes.len() {
                        return false;
                    }
                }
            }
        }
    }
    !tabs.is_empty()
}

const LAYOUT_VERSION: u64 = 2;

impl Layouts {
    /// Called by the launcher or project loader before the workspace is shown.
    pub fn load(engine: &Engine) -> anyhow::Result<Self> {
        let home = engine.home();
        let id = ProjectStore::new(home).identity(engine.cwd())?;
        anyhow::ensure!(
            id.strip_prefix("project-")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
            "Invalid project ID"
        );
        let file = home.root().join("layouts/egui").join(format!("{id}.json"));
        let mut state: Self = match std::fs::read(&file) {
            Ok(bytes) => Self::decode(serde_json::from_slice(&bytes)?)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self {
                selected: if engine.workspace_profile().is_some() {
                    Preset::Write
                } else {
                    Preset::Develop
                },
                ..Self::default()
            },
            Err(e) => return Err(e.into()),
        };
        state.file = Some(file);
        Ok(state)
    }

    fn decode(mut data: serde_json::Value) -> anyhow::Result<Self> {
        // E0 files have no schema field. Serde defaults fill in view state,
        // custom layouts and accessibility settings without rebuilding trees.
        if let Some(schema) = data.get("schema") {
            anyhow::ensure!(
                matches!(schema.as_u64(), Some(1..=LAYOUT_VERSION)),
                "Unsupported layout schema {schema}. Saved layout left unchanged."
            );
        }
        // Surface focus is transient. An obsolete window index must never
        // reach DockState's unchecked focused-surface accessor.
        for name in ["trees", "custom"] {
            if let Some(trees) = data.get_mut(name).and_then(|t| t.as_object_mut()) {
                for tree in trees.values_mut() {
                    if let Some(focus) = tree.get_mut("focused_surface") {
                        *focus = serde_json::Value::Null;
                    }
                }
            }
        }
        let legacy = data.get("schema").and_then(|v| v.as_u64()).unwrap_or(1) == 1;
        let mut state: Self = serde_json::from_value(data)?;
        // Only the old bundled layout assigned these host slots to Novelist.
        // Copy view state so the same slots in Write and Plan stay independent.
        if legacy && let Some(tree) = state.custom.get_mut("example.novelist.workbench.main") {
            for (old, name) in [
                (Pane::Manuscript, "manuscript"),
                (Pane::View(Kind::Timeline, 1), "timeline"),
                (Pane::View(Kind::Canvas, 1), "canvas"),
            ] {
                let key = format!("surface:example.novelist.workbench.{name}");
                let replacement = Pane::Missing(key.clone());
                if tree.find_tab(&replacement).is_none()
                    && let Some((_, tab)) = tree.iter_all_tabs_mut().find(|(_, tab)| **tab == old)
                {
                    if let Pane::View(kind, index) = old
                        && let Some(value) = state.views.get(&kind.key(index)).cloned()
                    {
                        state.views.entry(key).or_insert(value);
                    }
                    *tab = replacement;
                }
            }
        }
        anyhow::ensure!(
            state.trees.values().chain(state.custom.values()).all(valid),
            "Invalid dock tree. Saved layout left unchanged."
        );
        state.selected_custom = state
            .selected_custom
            .filter(|id| state.custom.contains_key(id));
        Ok(state)
    }
    /// Select a built-in layout without losing the layout Focus displaced.
    pub fn select_preset(&mut self, preset: Preset) {
        if preset == Preset::Focus {
            if self.selected != Preset::Focus || self.selected_custom.is_some() {
                self.focus_return = Some(FocusReturn {
                    preset: self.selected,
                    custom: self.selected_custom.clone(),
                });
            }
        } else {
            self.focus_return = None;
        }
        self.selected_custom = None;
        self.selected = preset;
    }

    pub fn in_focus(&self) -> bool {
        self.selected == Preset::Focus && self.selected_custom.is_none()
    }

    /// Returns false outside Focus so Escape can retain its normal behavior.
    pub fn leave_focus(&mut self) -> bool {
        if !self.in_focus() {
            return false;
        }
        let previous = self.focus_return.take();
        self.selected = previous
            .as_ref()
            .map(|p| p.preset)
            .filter(|p| *p != Preset::Focus)
            .unwrap_or(Preset::Develop);
        self.selected_custom = previous
            .and_then(|p| p.custom)
            .filter(|id| self.custom.contains_key(id));
        true
    }

    pub fn toggle_focus(&mut self) {
        if !self.leave_focus() {
            self.select_preset(Preset::Focus);
        }
    }

    pub fn bind_writing(&mut self, registration: &script::Registration) {
        self.bind_write_inspector(&registration.surfaces);
        self.writing_surfaces = registration.surfaces.clone();
        self.story_view = registration
            .views
            .iter()
            .find(|v| v.source == script::Source::Story)
            .map(|v| format!("plugin:{}", v.id));
    }

    /// Seed only absent presets. Persist the exact contribution IDs even if
    /// the project later disables or replaces its writing package.
    fn prepare_writing(&mut self) {
        if self.selected_custom.is_some()
            || self.trees.contains_key(&self.selected)
            || matches!(self.selected, Preset::Develop | Preset::Focus)
        {
            return;
        }
        let surface = |kind| {
            self.writing_surfaces
                .iter()
                .find(|s| s.kind == kind)
                .map(|s| Pane::Missing(format!("surface:{}", s.id)))
        };
        let Some(inspector) = surface(SurfaceKind::Manuscript) else {
            return;
        };
        let graph = || self.story_view.iter().cloned().map(Pane::Missing);
        let mut central: Vec<_> = match self.selected {
            Preset::Plan => surface(SurfaceKind::Canvas).into_iter().collect(),
            Preset::Explore => graph().collect(),
            Preset::Timeline => surface(SurfaceKind::Timeline).into_iter().collect(),
            _ => Vec::new(),
        };
        central.push(Pane::Editor);
        let mut dock = DockState::new(central);
        let tree = dock.main_surface_mut();
        let (left, right) = match self.selected {
            Preset::Write => (0.19, 0.23),
            Preset::Review => (0.22, 0.29),
            Preset::Plan => (0.19, 0.21),
            Preset::Timeline => (0.21, 0.),
            _ => (0.21, 0.21),
        };
        let mut navigation = vec![Pane::Explorer, Pane::Threads];
        if self.selected == Preset::Review
            && let Some(outline) = surface(SurfaceKind::Outline)
        {
            navigation.insert(0, outline);
        }
        let [main, _] = tree.split_left(NodeIndex::root(), left, navigation);
        if right > 0. {
            let mut tools = vec![Pane::Assistant, inspector];
            if self.selected == Preset::Review {
                tools.push(Pane::View(Kind::Reference, 1));
            }
            let [editor, _] = tree.split_right(main, 1. - right / (1. - left), tools);
            if self.selected == Preset::Research {
                let views: Vec<_> = graph().collect();
                if !views.is_empty() {
                    tree.split_above(editor, 0.58, views);
                }
            }
        }
        self.trees.insert(self.selected, dock);
    }

    /// Write can be opened before a plugin is installed. Bind its placeholder
    /// once without moving the tab or replacing any saved provider.
    pub fn bind_write_inspector(&mut self, surfaces: &[script::Surface]) {
        if let Some(tree) = self.trees.get_mut(&Preset::Write)
            && let Some(surface) = surfaces.iter().find(|s| s.kind == SurfaceKind::Manuscript)
        {
            let tab = Pane::Missing(format!("surface:{}", surface.id));
            if tree.find_tab(&tab).is_none()
                && let Some((_, slot)) = tree
                    .iter_all_tabs_mut()
                    .find(|(_, p)| **p == Pane::Manuscript)
            {
                *slot = tab;
            }
        }
    }

    pub fn show_story_memory(&mut self, surfaces: &[script::Surface]) {
        self.show_writing_panel(surfaces, SurfaceKind::StoryMemory);
    }

    pub fn show_draft_preview(&mut self, surfaces: &[script::Surface]) {
        self.show_writing_panel(surfaces, SurfaceKind::DraftPreview);
    }

    pub fn show_outline(&mut self, surfaces: &[script::Surface]) {
        self.show_writing_panel(surfaces, SurfaceKind::Outline);
    }

    fn show_writing_panel(&mut self, surfaces: &[script::Surface], kind: SurfaceKind) {
        let named = |kind| {
            surfaces
                .iter()
                .find(|s| s.kind == kind)
                .map(|s| Pane::Missing(format!("surface:{}", s.id)))
        };
        let Some(pane) = named(kind) else {
            return;
        };
        let tree = self.tree();
        if tree.find_tab(&pane).is_none() {
            if let Some(path) = named(SurfaceKind::Manuscript)
                .and_then(|p| tree.find_tab(&p))
                .or_else(|| tree.find_tab(&Pane::Manuscript))
                .or_else(|| tree.find_tab(&Pane::Assistant))
                .filter(|p| {
                    tree.find_tab(&Pane::Editor)
                        .is_none_or(|editor| editor.surface != p.surface || editor.node != p.node)
                })
            {
                // Put the newly opened tab in view even at narrow inspector widths.
                tree[path.surface][path.node].insert_tab(egui_dock::TabIndex(0), pane.clone());
            } else if let Some(editor) = tree.find_tab(&Pane::Editor) {
                tree[editor.surface].split_right(editor.node, 0.64, vec![pane.clone()]);
            }
        }
        self.show(pane);
    }

    pub fn show_panel(&mut self, pane: Pane, surfaces: &[script::Surface]) {
        let kind = match pane {
            Pane::Manuscript => Some(SurfaceKind::Manuscript),
            Pane::View(Kind::Timeline, 1) => Some(SurfaceKind::Timeline),
            Pane::View(Kind::Canvas, 1) => Some(SurfaceKind::Canvas),
            _ => None,
        };
        if let Some(surface) = surfaces.iter().find(|s| Some(s.kind) == kind)
            && self.tree().find_tab(&pane).is_none()
        {
            self.show(Pane::Missing(format!("surface:{}", surface.id)));
        } else {
            self.show(pane);
        }
    }

    pub fn current_contains(&self, pane: &Pane) -> bool {
        self.selected_custom
            .as_ref()
            .and_then(|id| self.custom.get(id))
            .or_else(|| self.trees.get(&self.selected))
            .is_some_and(|tree| tree.find_tab(pane).is_some())
    }

    pub fn tree(&mut self) -> &mut DockState<Pane> {
        self.dock().0
    }
    pub fn dock(&mut self) -> (&mut DockState<Pane>, &mut crate::views::Saved) {
        // Header and thread visibility queries can touch this tree before
        // paint. Always seed registered surfaces on the first access.
        self.prepare_writing();
        if let Some(id) = &self.selected_custom
            && let Some(tree) = self.custom.get_mut(id)
        {
            return (tree, &mut self.views);
        }
        let tree = self
            .trees
            .entry(self.selected)
            .or_insert_with(|| self.selected.build());
        (tree, &mut self.views)
    }
    pub fn show(&mut self, pane: Pane) {
        let tree = self.tree();
        if let Some(path) = tree.find_tab(&pane) {
            let _ = tree.set_active_tab(path);
            tree.set_focused_node_and_surface(egui_dock::NodePath::new(path.surface, path.node));
        } else {
            tree.push_to_focused_leaf(pane);
        }
    }
    fn contains(&self, pane: &Pane) -> bool {
        self.trees
            .values()
            .chain(self.custom.values())
            .any(|tree| tree.find_tab(pane).is_some())
    }

    pub const COMBINED: &str = "qt:combined";
    /// Keep the user's splits when contributions change. Missing providers
    /// retain their original slots until explicitly closed.
    pub fn combine(&mut self, reg: &script::Registration) {
        let panes: Vec<_> = Pane::contributions(reg).map(|(pane, _, _)| pane).collect();
        let dock = self.custom.entry(Self::COMBINED.into()).or_insert_with(|| {
            let mut dock = DockState::new(vec![Pane::Editor, Pane::Assistant]);
            let tree = dock.main_surface_mut();
            let mut right = panes.clone();
            if right.is_empty() {
                right.push(Pane::GRAPH);
            }
            let first = right.remove(0);
            let [editor, side] = tree.split_right(NodeIndex::root(), 0.48, vec![first]);
            if right.len() >= 3
                && let Some(i) = right.iter().position(|p| {
                    p.package_surface(&reg.surfaces)
                        .is_some_and(|s| s.kind == SurfaceKind::Workers)
                })
            {
                tree.split_below(editor, 0.72, vec![right.remove(i)]);
            }
            if right.len() >= 2 {
                let first = right.remove(0);
                let [_, bottom] = tree.split_below(side, 0.5, vec![first]);
                tree.split_right(bottom, 0.5, right);
            } else if !right.is_empty() {
                tree.split_below(side, 0.5, right);
            }
            dock
        });
        for pane in std::iter::once(Pane::Editor).chain(panes) {
            if dock.find_tab(&pane).is_none() {
                dock.push_to_focused_leaf(pane);
            }
        }
        self.focus_return = None;
        self.selected_custom = Some(Self::COMBINED.into());
    }

    pub fn apply_custom(&mut self, layout: &script::Layout, surfaces: &[script::Surface]) {
        self.custom.entry(layout.id.clone()).or_insert_with(|| {
            let mut main = vec![Pane::Missing(format!("plugin:{}", layout.graph))];
            let mut left = Vec::new();
            let mut right = Vec::new();
            for name in &layout.panels {
                match name.as_str() {
                    "Explorer" => left.push(Pane::Explorer),
                    "Threads" => left.push(Pane::Threads),
                    "Editor" => main.push(Pane::Editor),
                    "Assistant" => right.push(Pane::Assistant),
                    // Graph-only SDK 1.0 aliases have no registered owner.
                    "Manuscript" | "Timeline" | "Canvas" => {}
                    id => {
                        let pane = Pane::Missing(format!("surface:{id}"));
                        if pane.package_surface(surfaces).is_some_and(|s| {
                            matches!(
                                s.kind,
                                SurfaceKind::Manuscript
                                    | SurfaceKind::StoryMemory
                                    | SurfaceKind::Outline
                                    | SurfaceKind::DraftPreview
                            )
                        }) {
                            right.push(pane);
                        } else {
                            main.push(pane);
                        }
                    }
                }
            }
            let mut dock = DockState::new(main);
            let tree = dock.main_surface_mut();
            let mut center = NodeIndex::root();
            if !left.is_empty() {
                center = tree.split_left(center, 0.21, left)[0];
            }
            if !right.is_empty() {
                tree.split_right(center, 0.68, right);
            }
            dock
        });
        self.focus_return = None;
        self.selected_custom = Some(layout.id.clone());
    }

    pub fn view_menu(&mut self, ui: &mut egui::Ui) -> bool {
        let mut opened = false;
        for kind in Kind::ALL {
            let existing = |index| {
                let pane = Pane::View(kind, index);
                self.views.contains_key(&kind.key(index)) || self.contains(&pane)
            };
            let next = (2..=64).find(|&index| !existing(index));
            if ui
                .add_enabled(
                    next.is_some(),
                    egui::Button::new(format!("New {} view", kind.title())),
                )
                .clicked()
                && let Some(index) = next
            {
                self.show(Pane::View(kind, index));
                ui.close();
                return true;
            }
        }
        let copies: Vec<_> = self
            .views
            .keys()
            .filter_map(|key| Kind::parse(key))
            .filter(|p| matches!(p, Pane::View(_, i) if *i > 1))
            .collect();
        if !copies.is_empty() {
            ui.separator();
        }
        for pane in copies {
            if let Pane::View(kind, index) = pane {
                ui.horizontal(|ui| {
                    if ui.button(format!("{} {index}", kind.title())).clicked() {
                        opened = true;
                        self.show(pane.clone());
                        ui.close();
                    }
                    if !self.contains(&pane)
                        && ui
                            .small_button("Forget")
                            .on_hover_text("Remove this closed view’s saved selection and camera")
                            .clicked()
                    {
                        self.views.remove(&kind.key(index));
                    }
                });
            }
        }
        opened
    }
    pub fn reset(&mut self) {
        if let Some(id) = self.selected_custom.take() {
            self.custom.remove(&id);
        } else {
            self.trees.remove(&self.selected);
        }
    }
    pub fn snapshot(&self) -> anyhow::Result<serde_json::Value> {
        // A newly split node has an infinite placeholder rectangle until
        // its first paint. Rectangles are recomputed on every frame.
        let mut saved = Self {
            window_inset: self.window_inset,
            writing_surfaces: Vec::new(),
            story_view: None,
            views: self.views.clone(),
            custom: self.custom.clone(),
            selected_custom: self.selected_custom.clone(),
            focus_return: self.focus_return.clone(),
            trees: self.trees.clone(),
            selected: self.selected,
            light: self.light,
            reduced_motion: self.reduced_motion,
            blink_caret: self.blink_caret,
            activity_shortcut: self.activity_shortcut,
            writing: self.writing,
            activity: self.activity.clone(),
            recently_closed: self.recently_closed.clone(),
            document_pin: self.document_pin.clone(),
            fiction_assistant: self.fiction_assistant,
            file: None,
        };
        for tree in saved.trees.values_mut().chain(saved.custom.values_mut()) {
            // egui_dock consumes next_position/next_size on first paint. Its
            // serialized WindowState does not retain the egui Area geometry.
            // Seed the saved copy from the last painted root before resetting
            // transient node rectangles. Never lock the live window's size.
            for surface in tree.iter_surfaces_mut() {
                if let Surface::Window(nodes, window) = surface
                    && let Some(rect) = nodes.root_node().and_then(Node::rect)
                    && rect.is_finite()
                    && rect.is_positive()
                {
                    let outer = rect + FLOAT_PADDING + self.window_inset;
                    window.set_position(outer.min).set_size(outer.size());
                }
            }
            for (_, node) in tree.iter_all_nodes_mut() {
                node.set_rect(egui::Rect::ZERO);
                if let Node::Leaf(leaf) = node {
                    leaf.viewport = egui::Rect::ZERO;
                }
            }
        }
        let mut data = serde_json::to_value(saved)?;
        data["schema"] = LAYOUT_VERSION.into();
        Ok(data)
    }
}

const FLOAT_PADDING: egui::Margin = egui::Margin::symmetric(6, 4);

pub fn style(ui: &egui::Ui) -> egui_dock::Style {
    let mut style = egui_dock::Style::from_egui(ui.style());
    let visuals = ui.visuals();

    let mint = visuals.hyperlink_color;
    style.dock_area_padding = Some(FLOAT_PADDING);
    style.main_surface_border_stroke = egui::Stroke::NONE;
    style.tab_bar.height = 32.;
    style.tab_bar.inner_margin = egui::Margin::symmetric(5, 4);
    style.tab_bar.corner_radius = egui::CornerRadius::same(5);
    style.tab.spacing = 3.;
    for tab in [
        &mut style.tab.active,
        &mut style.tab.focused,
        &mut style.tab.inactive,
        &mut style.tab.hovered,
        &mut style.tab.inactive_with_kb_focus,
        &mut style.tab.active_with_kb_focus,
        &mut style.tab.focused_with_kb_focus,
    ] {
        tab.corner_radius = egui::CornerRadius::same(5);
        tab.outline_color = egui::Color32::TRANSPARENT;
    }
    style.tab.hline_below_active_tab_name = false;
    style.tab.inactive.bg_fill = visuals.window_fill;
    style.tab.hovered.bg_fill = visuals.widgets.hovered.weak_bg_fill;
    style.tab.tab_body.corner_radius = egui::CornerRadius::same(5);
    style.tab.tab_body.bg_fill = visuals.panel_fill;
    style.tab_bar.bg_fill = visuals.window_fill;
    style.tab_bar.hline_color = egui::Color32::TRANSPARENT;
    style.tab.active.bg_fill = visuals.panel_fill;
    style.tab.focused.bg_fill = visuals.selection.bg_fill;
    style.tab.focused.text_color = mint;
    style.tab.inactive.text_color = visuals.weak_text_color();
    style.tab.tab_body.inner_margin = egui::Margin::same(12);
    style.tab.tab_body.stroke =
        egui::Stroke::new(1., visuals.widgets.noninteractive.bg_stroke.color);
    style.separator.width = 5.;
    style.separator.color_idle = visuals.extreme_bg_color;
    style.separator.color_hovered = mint;
    style.separator.color_dragged = mint;
    style.separator.extra = 85.;
    style
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_novelist_layout_keeps_canvas_state_and_independent_host_tabs() {
        let mut layouts = Layouts::default();
        let canvas = Pane::View(Kind::Canvas, 1);
        layouts.show(canvas.clone());
        layouts.custom.insert(
            "example.novelist.workbench.main".into(),
            DockState::new(vec![canvas.clone(), Pane::Manuscript]),
        );
        layouts.views.insert(
            "Canvas".into(),
            serde_json::json!({"version":1,"data":{"zoom":2}}),
        );
        let mut saved = layouts.snapshot().unwrap();
        saved["schema"] = 1.into();
        let mut restored = Layouts::decode(saved).unwrap();
        let key = "surface:example.novelist.workbench.canvas";
        assert!(restored.tree().find_tab(&canvas).is_some());
        assert_eq!(restored.views[key], restored.views["Canvas"]);
        assert!(
            restored.custom["example.novelist.workbench.main"]
                .find_tab(&Pane::Missing(key.into()))
                .is_some()
        );
    }

    #[test]
    fn package_tabs_restore_only_with_the_declared_provider() {
        let surface = |id: &str| script::Surface {
            id: id.into(),
            title: "Inspector".into(),
            kind: SurfaceKind::Manuscript,
        };
        let original = surface("author.a.inspector");
        let layout = script::Layout {
            id: "author.a.main".into(),
            title: "Write".into(),
            graph: "author.a.story".into(),
            panels: vec!["Editor".into(), original.id.clone()],
        };
        let mut layouts = Layouts::default();
        layouts.apply_custom(&layout, std::slice::from_ref(&original));
        let mut restored = Layouts::decode(layouts.snapshot().unwrap()).unwrap();
        let tab = restored
            .tree()
            .iter_all_tabs()
            .map(|(_, tab)| tab)
            .find(|p| matches!(p, Pane::Missing(key) if key.starts_with("surface:")))
            .unwrap();
        assert!(tab.package_surface(&[]).is_none());
        assert!(
            tab.package_surface(&[surface("author.b.inspector")])
                .is_none()
        );
        assert_eq!(
            tab.package_surface(std::slice::from_ref(&original)),
            Some(&original)
        );
    }

    #[test]
    fn activating_after_plain_write_binds_the_inspector_once() {
        let mut layouts = Layouts {
            selected: Preset::Write,
            ..Default::default()
        };
        layouts.show(Pane::Services);
        let mut surface = script::Surface {
            id: "a.inspect".into(),
            title: "Inspector".into(),
            kind: SurfaceKind::Manuscript,
        };
        layouts.bind_write_inspector(std::slice::from_ref(&surface));
        layouts.show_panel(Pane::Manuscript, std::slice::from_ref(&surface));
        surface.id = "b.inspect".into();
        layouts.bind_write_inspector(&[surface]);
        assert!(layouts.tree().find_tab(&Pane::Services).is_some());
        assert!(layouts.tree().find_tab(&Pane::Manuscript).is_none());
        assert!(
            layouts
                .tree()
                .find_tab(&Pane::Missing("surface:a.inspect".into()))
                .is_some()
        );
        assert!(
            layouts
                .tree()
                .find_tab(&Pane::Missing("surface:b.inspect".into()))
                .is_none()
        );
    }

    #[test]
    fn story_memory_preserves_editor_and_saved_provider_slot() {
        let mut layouts = Layouts {
            selected: Preset::Focus,
            ..Default::default()
        };
        let surface = script::Surface {
            id: "author.memory".into(),
            title: "Story Memory".into(),
            kind: SurfaceKind::StoryMemory,
        };
        let tab = Pane::Missing("surface:author.memory".into());
        let surfaces = std::slice::from_ref(&surface);
        layouts.show_story_memory(surfaces);
        let mut restored = Layouts::decode(layouts.snapshot().unwrap()).unwrap();
        let path = restored.tree().find_tab(&tab).unwrap();
        assert_ne!(
            restored.tree().find_tab(&Pane::Editor).unwrap().node,
            path.node
        );
        restored.show_story_memory(&[]);
        assert_eq!(restored.tree().find_tab(&tab), Some(path));
        restored.show_story_memory(surfaces);
        assert_eq!(
            restored
                .tree()
                .iter_all_tabs()
                .filter(|(_, pane)| **pane == tab)
                .count(),
            1
        );
        restored.selected = Preset::Write;
        assert!(restored.tree().find_tab(&tab).is_none());
    }

    #[test]
    fn focus_returns_to_previous_builtin_and_custom_after_snapshot() {
        let mut layouts = Layouts {
            selected: Preset::Plan,
            ..Default::default()
        };
        layouts.show(Pane::Services);
        layouts.toggle_focus();
        assert!(layouts.in_focus());
        let mut restored = Layouts::decode(layouts.snapshot().unwrap()).unwrap();
        assert!(restored.leave_focus());
        assert_eq!(restored.selected, Preset::Plan);
        assert!(restored.tree().find_tab(&Pane::Services).is_some());
        restored.custom.insert(
            "custom.layout".into(),
            DockState::new(vec![Pane::Editor, Pane::Services]),
        );
        restored.selected_custom = Some("custom.layout".into());
        restored.toggle_focus();
        let mut reopened = Layouts::decode(restored.snapshot().unwrap()).unwrap();
        assert!(reopened.leave_focus());
        assert_eq!(reopened.selected_custom.as_deref(), Some("custom.layout"));
        assert!(reopened.tree().find_tab(&Pane::Services).is_some());
        assert!(!reopened.leave_focus());
    }

    #[test]
    fn writing_presets_keep_customizations_and_provider_identity_across_reloads() {
        let mut registration = script::Registration::default();
        for (id, kind) in [
            ("writer.inspect", SurfaceKind::Manuscript),
            ("writer.board", SurfaceKind::Canvas),
        ] {
            registration.surfaces.push(script::Surface {
                id: id.into(),
                title: id.into(),
                kind,
            });
        }
        let mut layouts = Layouts {
            selected: Preset::Plan,
            ..Default::default()
        };
        layouts.bind_writing(&registration);
        assert!(
            layouts
                .tree()
                .find_tab(&Pane::Missing("surface:writer.board".into()))
                .is_some()
        );
        layouts.show_panel(Pane::Manuscript, &registration.surfaces);
        assert!(layouts.tree().find_tab(&Pane::Manuscript).is_none());
        layouts.show(Pane::Services);
        let mut restored = Layouts::decode(layouts.snapshot().unwrap()).unwrap();
        registration.surfaces[0].id = "other.inspect".into();
        restored.bind_writing(&registration);
        assert!(restored.tree().find_tab(&Pane::Services).is_some());
        assert!(
            restored
                .tree()
                .find_tab(&Pane::Missing("surface:writer.inspect".into()))
                .is_some()
        );
        restored.reset();
        assert!(
            restored
                .tree()
                .find_tab(&Pane::Missing("surface:other.inspect".into()))
                .is_some()
        );
        assert!(restored.tree().find_tab(&Pane::Services).is_none());
    }

    #[test]
    fn combined_workspace_preserves_splits_and_does_not_mutate_write() {
        let mut layouts = Layouts {
            selected: Preset::Write,
            ..Default::default()
        };
        layouts.show(Pane::Services);
        let write = layouts.snapshot().unwrap()["trees"].clone();
        let mut reg = script::Registration::default();
        for (id, source) in [
            ("calls", script::Source::Calls),
            ("story", script::Source::Story),
        ] {
            reg.views.push(script::GraphView {
                id: id.into(),
                title: id.into(),
                source,
            });
        }
        for (id, kind) in [
            ("worker", SurfaceKind::Workers),
            ("arm", SurfaceKind::Simulation),
            ("source", SurfaceKind::Reference),
            ("book", SurfaceKind::Manuscript),
        ] {
            reg.surfaces.push(script::Surface {
                id: id.into(),
                title: id.into(),
                kind,
            });
        }
        layouts.combine(&reg);
        for id in ["worker", "arm", "source"] {
            assert!(
                layouts
                    .tree()
                    .find_tab(&Pane::Missing(format!("surface:{id}")))
                    .is_some()
            );
        }
        assert!(
            layouts
                .tree()
                .find_tab(&Pane::Missing("surface:book".into()))
                .is_none()
        );
        let calls = Pane::Missing("plugin:calls".into());
        let story = Pane::Missing("plugin:story".into());
        let tree = layouts.tree();
        assert_ne!(
            tree.find_tab(&calls).unwrap().node,
            tree.find_tab(&story).unwrap().node
        );
        layouts.show(Pane::Kinematics);
        let mut restored = Layouts::decode(layouts.snapshot().unwrap()).unwrap();
        let before = serde_json::to_value(restored.tree()).unwrap();
        reg.views.reverse();
        reg.surfaces.retain(|s| s.kind != SurfaceKind::Reference);
        restored.combine(&reg);
        assert_eq!(serde_json::to_value(restored.tree()).unwrap(), before);
        restored.selected_custom = None;
        assert_eq!(restored.snapshot().unwrap()["trees"], write);
    }

    #[test]
    fn unversioned_presets_keep_custom_geometry_and_future_schemas_are_read_only() {
        let mut original = Layouts {
            selected: Preset::Write,
            writing: Some(true),
            ..Layouts::default()
        };
        original.show(Pane::Missing("addon.story".into()));
        original.show(Pane::Services);
        let snapshot = original.snapshot().unwrap();
        let old = serde_json::json!({
            "selected":"Write", "trees":snapshot["trees"], "light":true, "writing":true
        });
        let mut restored = Layouts::decode(old).unwrap();
        assert_eq!(restored.selected, Preset::Write);
        assert!(restored.light && restored.writing == Some(true));
        assert!(
            restored
                .tree()
                .find_tab(&Pane::Missing("addon.story".into()))
                .is_some()
        );
        let mut upgraded = restored.snapshot().unwrap();
        assert_eq!(upgraded["schema"], LAYOUT_VERSION);
        assert_eq!(upgraded["trees"], snapshot["trees"]);
        upgraded["schema"] = (LAYOUT_VERSION + 1).into();
        assert!(Layouts::decode(upgraded).is_err());
    }

    #[test]
    fn reset_does_not_erase_other_presets_or_rearranged_tabs() {
        let mut layouts = Layouts::default();
        for preset in Preset::ALL {
            layouts.selected = preset;
            assert!(valid(layouts.tree()));
        }
        layouts.selected = Preset::Focus;
        layouts.show(Pane::Services);
        layouts.selected = Preset::Plan;
        layouts.reset();
        let mut saved: Layouts = serde_json::from_value(layouts.snapshot().unwrap()).unwrap();
        assert!(saved.tree().find_tab(&Pane::Services).is_none());
        saved.selected = Preset::Focus;
        assert!(saved.tree().find_tab(&Pane::Services).is_some());
        assert!(saved.trees.values().all(valid));
    }

    #[test]
    fn unknown_panes_round_trip_without_losing_layout() {
        let pane = Pane::Missing("future-pane".to_owned());
        let json = serde_json::to_string(&pane).unwrap();
        assert_eq!(json, "\"future-pane\"");
        assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), pane);

        let mut layouts = Layouts::default();
        layouts.show(pane.clone());
        let snapshot = layouts.snapshot().unwrap();
        let restored: Layouts = serde_json::from_value(snapshot).unwrap();
        assert!(
            restored
                .trees
                .values()
                .any(|tree| tree.find_tab(&pane).is_some())
        );
    }

    #[test]
    fn persisted_identifiers_deserialize_to_known_panes() {
        for pane in Pane::ALL {
            let json = serde_json::to_string(&pane).unwrap();
            assert_eq!(serde_json::from_str::<Pane>(&json).unwrap(), pane);
        }
        for label in ["Project settings", "MCP", "Local models", "Subagents"] {
            let pane = Pane::Missing(label.to_owned());
            assert_eq!(
                serde_json::from_str::<Pane>(&format!("\"{label}\"")).unwrap(),
                pane
            );
        }
    }
}
