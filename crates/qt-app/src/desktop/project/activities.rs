//! Presentation follows selection. Choosing an activity never grants tools.
use super::*;
use qt_runtime::qt_extensions::workbench::script::{
    ActivityDescriptor, ActivityKind, ActivityTone, SurfaceKind,
};

pub(crate) struct Activities {
    pub items: Vec<ActivityDescriptor>,
    active: usize,
    robot: bool,
    pub companion: usize,
    pub(super) pin: Option<companion::ContextPin>,
    secondary: bool,
    last_path: Option<PathBuf>,
    restored_choice: bool,
    pending: bool,
    destination: Option<Pane>,
}

fn text_activity(prose: bool) -> ActivityDescriptor {
    let (name, title, nav, review) = if prose {
        (
            "novel",
            "Novel",
            vec!["Story", "World", "Narrative", "Files"],
            "Prose proposals",
        )
    } else {
        (
            "software",
            "Software",
            vec!["Files", "Symbols"],
            "Diff and tests",
        )
    };
    ActivityDescriptor {
        id: format!("qt.{name}.activity"),
        title: title.into(),
        kind: if prose {
            ActivityKind::Novel
        } else {
            ActivityKind::Software
        },
        navigator_view: None,
        inspector_view: None,
        overview_view: None,
        navigator: nav.into_iter().map(String::from).collect(),
        overview: if prose {
            "Drafts and scenes"
        } else {
            "Project files and symbols"
        }
        .into(),
        surface: "Editor".into(),
        context: vec![],
        create: vec!["new_draft".into()],
        layouts: vec![if prose { "Write" } else { "Develop" }.into()],
        review: review.into(),
        extensions: if prose {
            vec!["md".into(), "markdown".into()]
        } else {
            vec![]
        },
        tone: if prose {
            ActivityTone::Prose
        } else {
            ActivityTone::Compact
        },
    }
}

impl Activities {
    pub(super) fn new(reg: &Registration, layouts: &mut Layouts) -> Self {
        let mut items = reg.activities.clone();
        // Keep already pinned versions of the original workbenches usable.
        // Labels and visual tone never select an editor adapter.
        for item in &mut items {
            if item.surface == "Editor" && item.kind == ActivityKind::Custom {
                item.kind = match item.id.as_str() {
                    "example.novelist.workbench.novel.activity" => ActivityKind::Novel,
                    "example.development.workbench.software.activity" => ActivityKind::Software,
                    _ => continue,
                };
            }
        }
        for prose in [false, true] {
            let fallback = text_activity(prose);
            if !items.iter().any(|a| a.kind == fallback.kind) {
                items.push(fallback);
            }
        }
        let saved = items
            .iter()
            .position(|a| Some(&a.id) == layouts.activity.as_ref());
        let active = saved
            .or_else(|| {
                layouts.writing.map(|w| {
                    items
                        .iter()
                        .position(|a| {
                            a.kind
                                == if w {
                                    ActivityKind::Novel
                                } else {
                                    ActivityKind::Software
                                }
                        })
                        .unwrap_or(0)
                })
            })
            .unwrap_or(0);
        let robot = reg
            .surfaces
            .iter()
            .any(|s| s.id == items[active].surface && s.kind == SurfaceKind::Simulation);
        let pending = items[active].surface != "Editor" && layouts.activity.is_none();
        if layouts.activity.is_none()
            && layouts.selected_custom.is_none()
            && items[active].tone == ActivityTone::Prose
            && layouts.selected == Preset::Develop
            && layouts.writing.is_none()
        {
            layouts.selected = Preset::Write;
        }
        Self {
            items,
            active,
            robot,
            companion: 0,
            pin: None,
            secondary: false,
            last_path: None,
            restored_choice: saved.is_some() || layouts.writing.is_some(),
            pending,
            destination: None,
        }
    }
    pub fn current(&self) -> &ActivityDescriptor {
        &self.items[self.active]
    }
    pub fn is_prose(&self) -> bool {
        self.current().tone == ActivityTone::Prose
    }
    pub fn is_novel(&self) -> bool {
        self.current().kind == ActivityKind::Novel
    }
    fn surface_activity(&self, id: &str) -> Option<usize> {
        if self.current().surface == id {
            return Some(self.active);
        }
        let mut matches = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, a)| a.surface == id);
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }

    pub(super) fn resume_tab(&mut self, path: Option<PathBuf>) {
        if self.restored_choice {
            self.last_path = path;
        }
    }

    pub(super) fn tab_selected(&mut self, tab: &Pane, files: &Files) {
        let index = match tab {
            Pane::Missing(key) => key
                .strip_prefix("surface:")
                .or_else(|| key.strip_prefix("plugin:"))
                .and_then(|id| self.surface_activity(id)),
            Pane::Editor if self.current().surface != "Editor" => {
                let path = files.selected_path();
                let ext = path
                    .as_ref()
                    .and_then(|p| p.extension())
                    .and_then(|e| e.to_str())
                    .unwrap_or("");
                self.items
                    .iter()
                    .position(|a| {
                        a.surface == "Editor"
                            && a.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
                    })
                    .or_else(|| {
                        self.items
                            .iter()
                            .position(|a| a.kind == ActivityKind::Software)
                    })
            }
            _ => None,
        };
        if let Some(index) = index
            && index != self.active
        {
            self.choose(index);
        }
    }
    pub fn is_robot(&self) -> bool {
        self.robot
    }
    /// Use the same dock identity as the view menu and restored layouts.
    /// Queue the change until the dock has released its mutable tree borrow.
    pub fn destination_button(
        &mut self,
        ui: &mut egui::Ui,
        reg: &Registration,
        role: impl FnOnce(&ActivityDescriptor) -> Option<&str>,
    ) -> bool {
        let Some(id) = role(self.current()) else {
            return false;
        };
        let (pane, title) = if let Some(view) = reg.views.iter().find(|v| v.id == id) {
            (Pane::Missing(format!("plugin:{id}")), &view.title)
        } else if let Some(view) = reg.surfaces.iter().find(|v| v.id == id) {
            (Pane::Missing(format!("surface:{id}")), &view.title)
        } else {
            return false;
        };
        if ui.button(title).clicked() {
            self.destination = Some(pane);
            ui.ctx().request_repaint();
            return true;
        }
        false
    }
    pub fn open(&mut self) {
        self.pending = true;
    }
    pub fn choose(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.destination = None;
        self.restored_choice = true;
        self.active = index;
        self.pending = true;
        self.secondary = false;
        self.companion = 0;
    }
    pub(super) fn sync(&mut self, files: &mut Files, layouts: &mut Layouts, reg: &Registration) {
        if let Some(recovered) = files.take_restored_tab() {
            self.resume_tab(Some(recovered));
        }
        let path = files.selected_path();
        if self.last_path != path {
            self.last_path = path;
            if let Some(path) = &self.last_path {
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
                if let Some(i) = self
                    .items
                    .iter()
                    .position(|a| a.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
                    .or_else(|| {
                        self.items
                            .iter()
                            .position(|a| a.kind == ActivityKind::Software)
                    })
                    && i != self.active
                {
                    self.choose(i);
                }
            }
        }
        let destination = self.destination.take();
        if !std::mem::take(&mut self.pending) && destination.is_none() {
            return;
        }
        let id = &self.items[self.active].surface;
        self.robot = reg
            .surfaces
            .iter()
            .any(|s| s.id == *id && s.kind == SurfaceKind::Simulation);
        // An auxiliary destination should not replace the activity's main surface.
        let pane = if let Some(destination) = destination {
            destination
        } else if id == "Editor" {
            Pane::Editor
        } else if reg.views.iter().any(|v| v.id == *id) {
            Pane::Missing(format!("plugin:{id}"))
        } else {
            Pane::Missing(format!("surface:{id}"))
        };
        if layouts.tree().find_tab(&pane).is_none()
            && layouts.tree().find_tab(&Pane::Editor).is_some()
        {
            layouts.show(Pane::Editor);
        }
        layouts.show(pane);
    }
    pub fn breadcrumb(&self, files: &Files) -> String {
        if self.current().surface != "Editor" {
            return self.current().title.clone();
        }
        if self.is_novel()
            && let Some(scene) = files.selected_scene()
        {
            return [scene.chapter, scene.title]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ");
        }
        files.selected_path().map_or_else(
            || self.current().title.clone(),
            |p| p.to_string_lossy().replace(['/', '\\'], " / "),
        )
    }
}
impl Viewer<'_> {
    pub(super) fn activity_navigator(&mut self, ui: &mut egui::Ui) {
        let a = &mut self.activities;
        let mut index = a.active;
        egui::ComboBox::from_id_salt("activity")
            .selected_text(&a.current().title)
            .show_ui(ui, |ui| {
                for (i, item) in a.items.iter().enumerate() {
                    ui.selectable_value(&mut index, i, &item.title)
                        .on_hover_text(&item.overview);
                }
            });
        if index != a.active {
            a.choose(index);
            ui.ctx().request_repaint();
            return;
        }
        a.destination_button(ui, self.registration, |a| a.navigator_view.as_deref());
        if a.is_robot() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut a.secondary, false, "Robot");
                ui.selectable_value(&mut a.secondary, true, "Files");
            });
            if !a.secondary {
                self.package_arm.navigator(ui);
                return;
            }
        } else if a.is_novel() {
            self.files.explorer(ui, a.current(), true);
            return;
        } else if a.current().kind == ActivityKind::Software {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut a.secondary, false, "Files");
                ui.selectable_value(&mut a.secondary, true, "Symbols");
            });
            if a.secondary {
                self.files.software_symbols(ui);
                return;
            }
        } else {
            ui.strong(&a.current().overview);
            for section in &a.current().navigator {
                ui.label(section);
            }
            if ui.button(format!("Open {}", a.current().title)).clicked() {
                a.pending = true;
            }
        }
        self.files.explorer(ui, a.current(), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_labels_do_not_select_an_adapter_or_override_a_restored_choice() {
        let mut custom = text_activity(true);
        custom.id = "example.custom.activity".into();
        custom.kind = ActivityKind::Custom;
        let mut novel = text_activity(true);
        novel.navigator = vec!["Chapitres".into()];
        let reg = Registration {
            activities: vec![custom, novel],
            ..Default::default()
        };
        let mut layouts = Layouts::default();
        layouts.writing = Some(true);
        layouts.fiction_assistant = Some(false);
        let mut activity = Activities::new(&reg, &mut layouts);
        assert!(activity.is_novel());
        assert_eq!(layouts.fiction_assistant, Some(false));
        activity.choose(0);
        assert!(!activity.is_novel());
        layouts.activity = Some(activity.current().id.clone());
        let mut resumed = Activities::new(&reg, &mut layouts);
        resumed.resume_tab(Some("code.rs".into()));
        assert_eq!(resumed.last_path, Some("code.rs".into()));
        assert_eq!(resumed.current().id, "example.custom.activity");
    }

    #[test]
    fn shared_graph_does_not_steal_another_activity() {
        let mut one = text_activity(false);
        one.id = "example.one.activity".into();
        one.kind = ActivityKind::Custom;
        one.surface = "example.graph".into();
        let mut two = one.clone();
        two.id = "example.two.activity".into();
        let reg = Registration {
            activities: vec![one, two],
            ..Default::default()
        };
        let mut active = Activities::new(&reg, &mut Layouts::default());
        active.choose(1);
        assert_eq!(active.surface_activity("example.graph"), Some(1));
        active.choose(2);
        assert_eq!(active.surface_activity("example.graph"), None);
    }
}
