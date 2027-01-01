//! Spatial state belongs to the user's workspace. Project data and navigation
//! authority stay with the same services used by the docked editor.
mod anchor;
mod canvas;
mod inspector;
mod storage;
use super::*;
use egui::{Pos2, Rect, Vec2, vec2};
use qt_runtime::workspace_graph::Domain;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Lens {
    #[default]
    Activity,
    Dependencies,
    Resources,
    Knowledge,
    Health,
}
impl Lens {
    const ALL: [Self; 5] = [
        Self::Activity,
        Self::Dependencies,
        Self::Resources,
        Self::Knowledge,
        Self::Health,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Activity => "Activity",
            Self::Dependencies => "Dependencies",
            Self::Resources => "Resources",
            Self::Knowledge => "Knowledge",
            Self::Health => "Health",
        }
    }
    fn domain(self) -> Option<Domain> {
        match self {
            Self::Dependencies => Some(Domain::Calls),
            Self::Knowledge => Some(Domain::Story),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Camera {
    center: Vec2,
    scale: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            scale: 1.,
        }
    }
}
impl Camera {
    const MIN_SCALE: f32 = 0.005;
    const MAX_SCALE: f32 = 3.5;

    fn fit(viewport: Vec2, bounds: Rect) -> Self {
        let room = (viewport - Vec2::splat(16.)).max(Vec2::splat(1.));
        Self {
            center: bounds.center().to_vec2(),
            scale: (room / bounds.size())
                .min_elem()
                .clamp(Self::MIN_SCALE, 2.1),
        }
    }

    fn screen(self, rect: Rect, world: Vec2) -> Pos2 {
        rect.center() + (world - self.center) * self.scale
    }
    fn world(self, rect: Rect, pointer: Pos2) -> Vec2 {
        self.center + (pointer - rect.center()) / self.scale
    }
    fn zoom(&mut self, rect: Rect, pointer: Pos2, factor: f32) {
        let before = self.world(rect, pointer);
        self.scale = (self.scale * factor).clamp(Self::MIN_SCALE, Self::MAX_SCALE);
        self.center += before - self.world(rect, pointer);
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Mark {
    camera: Camera,
    lens: Lens,
    project: Option<String>,
    session: Option<String>,
    detail: Option<Detail>,
    selection: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<anchor::Anchor>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct State {
    camera: Camera,
    lens: Lens,
    positions: BTreeMap<String, Vec2>,
    #[serde(default)]
    slots: BTreeMap<String, Vec<Option<String>>>,
    marks: BTreeMap<String, Mark>,
}

struct PendingBookmark {
    page: Page,
    mark: Mark,
}

#[derive(Default)]
pub(super) struct Map {
    state: State,
    store: Option<storage::Store>,
    dirty: Option<Instant>,
    pub(super) inspector: bool,
    transition: Option<crate::viewport::CameraMotion>,
    list: bool,
    search: String,
    list_page: usize,
    detail_pages: std::collections::HashMap<(String, Lens), usize>,
    name: String,
    selected: Option<PathBuf>,
    center_on: Option<String>,
    fit: bool,
    last_step: Option<f64>,
    drag: Option<canvas::Drag>,
    press: Option<canvas::Press>,
    pending_bookmark: Option<PendingBookmark>,
    pub(super) graphs: BTreeMap<String, crate::graph::Sources>,
}

impl Map {
    pub(super) fn open(w: &mut Workspace) -> Self {
        if w.runtime.options().no_session {
            return Self::default();
        }
        match storage::Store::open(w.runtime.agent_home().root()) {
            Ok((store, state)) => Self {
                fit: state.positions.is_empty(),
                store,
                state,
                ..Default::default()
            },
            Err(e) => {
                w.notice = Some(format!("Spatial workspace unavailable · {e:#}"));
                Self::default()
            }
        }
    }
    fn changed(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }
    pub(super) fn flush(&mut self, writer: &mpsc::Sender<Write>, force: bool) {
        if self
            .dirty
            .is_some_and(|t| force || t.elapsed() >= Duration::from_millis(300))
        {
            self.dirty = None;
            if let Some(store) = &self.store
                && writer
                    .send(Write::Atlas(
                        store.file.clone(),
                        Box::new(self.state.clone()),
                    ))
                    .is_err()
            {
                self.dirty = Some(Instant::now());
            }
        }
    }
    pub(super) fn retry(&mut self, path: &std::path::Path) -> bool {
        if self.store.as_ref().map(|store| store.file.as_path()) != Some(path) {
            return false;
        }
        // The writer reports only after atomic publication failed. Keep the
        // latest in-memory state dirty so a hidden workspace/map retries too.
        self.dirty.get_or_insert_with(Instant::now);
        true
    }
    // Navigation may wait on a project, conversation or file worker. Apply
    // the saved pose and selection only after the requested page is current.
    pub(super) fn finish_bookmark(&mut self, w: &mut Workspace, current: &Page) {
        let Some(PendingBookmark { mut page, mark }) = self.pending_bookmark.take() else {
            return;
        };
        if let Page::Thread(_, id) | Page::Detail(_, id, _) = &page
            && id.is_empty()
        {
            page.bind_thread(w);
        }
        if &page != current || (mark.project.is_some() && mark.project != w.identity) {
            return;
        }
        if page == Page::Portfolio {
            self.list = false;
            self.search.clear();
            self.center_on = None;
            self.fit = false;
        }
        self.graphs.clear();
        self.transition = None;
        self.state.camera = mark.camera;
        self.state.lens = mark.lens;
        self.changed();
        if let Page::Detail(_, _, Detail::Artifact(path) | Detail::Focus(path)) = page
            && let Some(range) = mark.selection
            && w.files.selected_path().as_ref() == Some(&path)
        {
            let anchor = mark.anchor;
            let resolved = match anchor {
                Some(anchor) => w
                    .files
                    .open_documents()
                    .get(&path)
                    .and_then(|doc| anchor.resolve(doc.text(), range)),
                None => Some(range),
            };
            if let Some(range) = resolved {
                w.files.restore_atlas_selection(range);
            } else {
                w.files.show_full_document();
                w.notice = Some(
                    "Bookmark passage changed or is ambiguous. Opened the full document.".into(),
                );
            }
        }
    }
    fn bookmark(&mut self, w: &Workspace, page: &Page) -> Result<(), String> {
        let mut mark = Mark {
            camera: self.state.camera,
            lens: self.state.lens,
            project: None,
            session: None,
            detail: None,
            selection: None,
            anchor: None,
        };
        let mut title = "Map".to_string();
        if page != &Page::Portfolio {
            mark.project = Some(
                w.identity
                    .clone()
                    .ok_or("Save this project locally to bookmark it")?,
            );
            title = w.name.clone();
            if let Page::Detail(_, session, detail) = page {
                match detail {
                    Detail::Overview => title.push_str(" · Overview"),
                    Detail::Structure => title.push_str(" · Structure"),
                    Detail::Activity => {
                        let t = &w.threads[w.selected];
                        mark.session = Some(session.clone());
                        title = format!("{} · {}", w.name, t.name);
                    }
                    Detail::Artifact(path) | Detail::Focus(path) => {
                        if w.files.selected_path().as_ref() != Some(path) {
                            return Err("Wait for the document to open".into());
                        }
                        mark.selection = w.files.atlas_selection();
                        if let Some(range) = mark.selection {
                            mark.anchor = Some(
                                w.files
                                    .open_documents()
                                    .get(path)
                                    .and_then(|doc| anchor::Anchor::capture(doc.text(), range))
                                    .ok_or("Select the current passage again before bookmarking")?,
                            );
                        }
                        title = format!("{} · {}", w.name, path.display());
                    }
                }
                mark.detail = Some(detail.clone());
            }
        }
        if self.state.marks.len() >= 64 {
            return Err("Remove a bookmark before saving another".into());
        }
        if !self.name.trim().is_empty() {
            title = self.name.trim().to_owned();
        }
        let base: String = title.chars().take(80).collect();
        let mut name = base.clone();
        let mut suffix = 2;
        while self.state.marks.contains_key(&name) {
            name = format!("{base} ({suffix})");
            suffix += 1;
        }
        self.state.marks.insert(name, mark);
        self.name.clear();
        self.changed();
        Ok(())
    }
    fn recall(
        &mut self,
        mark: Mark,
        work: &[Workspace],
        projects: &Catalog,
    ) -> Result<Action, String> {
        let page = if let Some(identity) = &mark.project {
            let w = work.iter().find(|w| {
                w.identity.as_ref() == Some(identity)
                    && projects.matches_workspace(&w.root, Some(identity))
            });
            let root = w
                .map(|w| w.root.clone())
                .or_else(|| {
                    projects
                        .identities
                        .iter()
                        .find_map(|(path, id)| (id == identity).then(|| path.clone()))
                })
                .ok_or("Bookmark project is no longer available")?;
            if matches!(mark.detail, Some(Detail::Activity)) && mark.session.is_none() {
                return Err("Bookmark thread is no longer available".into());
            }
            if let Some(session) = &mark.session
                && (session.is_empty()
                    || w.is_some_and(|w| {
                        !w.threads.iter().any(|thread| thread.id == *session)
                            && !w.saved.iter().any(|row| row.id == *session)
                    }))
            {
                return Err("Bookmark thread is no longer available".into());
            }
            let session = mark.session.clone().unwrap_or_else(|| {
                w.map(|w| w.threads[w.selected].id.clone())
                    .unwrap_or_default()
            });
            if let Some(detail) = mark.detail.clone() {
                if let Detail::Artifact(path) | Detail::Focus(path) = &detail
                    && !trail::relative(path)
                {
                    return Err("Invalid document bookmark".into());
                }
                Page::Detail(root, session, detail)
            } else {
                Page::Thread(root, session)
            }
        } else {
            Page::Portfolio
        };
        self.pending_bookmark = Some(PendingBookmark {
            page: page.clone(),
            mark,
        });
        Ok(Action::Visit(page))
    }
}

impl Desktop {
    // Plain wheel events remain with the editor, dock, or graph. A modified
    // wheel gesture can traverse scales without consuming a text shortcut.
    pub(super) fn semantic_step(&mut self, ctx: &egui::Context) -> Option<Action> {
        if egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return None;
        }
        let (time, direction) = ctx.input(|i| {
            let delta = i.events.iter().find_map(|event| match event {
                egui::Event::MouseWheel {
                    modifiers, delta, ..
                } if modifiers.command && delta.y.abs() > 0.1 => Some(delta.y),
                _ => None,
            });
            (i.time, delta)
        });
        let delta = direction?;
        if let Some(pos) = ctx.pointer_hover_pos()
            && ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("reading-bounds")))
                .is_some_and(|bounds| bounds.contains(pos))
        {
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("reading-zoom"),
                    if delta > 0. { 1i8 } else { -1i8 },
                )
            });
            return None;
        }
        let current = self.history.current().level();
        if current == 0 {
            return None;
        }
        if self.map.last_step.is_some_and(|last| time - last < 0.25) {
            return None;
        }
        self.map.last_step = Some(time);
        let target = if delta > 0. {
            (current + 1).min(4)
        } else {
            current - 1
        };
        let w = &self.work[self.current];
        if target == 0 {
            self.map.selected = Some(w.root.clone());
            self.map.center_on = w.identity.clone();
            self.map.search.clear();
            self.map.list = false;
            self.atlas = Default::default();
        }
        if target == current {
            return None;
        }
        Page::at(target, w).map(Action::Visit)
    }
    pub(super) fn bookmarks(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let mut recall = None;
        egui::containers::menu::SubMenuButton::new("Bookmarks")
            .config(
                egui::containers::menu::MenuConfig::default()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
            )
            .ui(ui, |ui| {
                ui.set_min_width(215.);
                ui.add(
                    egui::TextEdit::singleline(&mut self.map.name)
                        .hint_text("Bookmark name")
                        .char_limit(80)
                        .desired_width(211.),
                );
                if ui.button("Save this view").clicked() {
                    if let Err(e) = self
                        .map
                        .bookmark(&self.work[self.current], self.history.current())
                    {
                        self.work[self.current].notice = Some(e)
                    }
                    ui.close();
                }
                let mut remove = None;
                if !self.map.state.marks.is_empty() {
                    ui.separator();
                }
                egui::ScrollArea::vertical()
                    .max_height(320.)
                    .show(ui, |ui| {
                        for (name, mark) in &self.map.state.marks {
                            ui.horizontal(|ui| {
                                if ui
                                    .add_sized([184., 23.], egui::Button::new(name).truncate())
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    recall = Some(mark.clone());
                                    ui.close();
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Remove bookmark")
                                    .clicked()
                                {
                                    remove = Some(name.clone());
                                }
                            });
                        }
                    });
                if let Some(key) = remove {
                    self.map.state.marks.remove(&key);
                    self.map.changed();
                }
            });
        if let Some(mark) = recall
            && self.loading.is_none()
            && self.detail.is_none()
        {
            match self.map.recall(mark, &self.work, &self.projects) {
                Ok(next) => {
                    if matches!(next, Action::Visit(Page::Portfolio)) {
                        self.atlas = Default::default();
                    }
                    *action = Some(next);
                }
                Err(e) => self.work[self.current].notice = Some(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_flush_requeues_the_latest_map_snapshot() {
        let home = tempfile::tempdir().unwrap();
        let (store, state) = storage::Store::open(home.path()).unwrap();
        let store = store.expect("test owns the atlas lock");
        let file = store.file.clone();
        std::fs::create_dir(&file).unwrap();
        let mut map = Map {
            store: Some(store),
            state,
            ..Default::default()
        };
        map.state.camera.center = vec2(27., -9.);
        map.changed();

        let (tx, rx) = std::sync::mpsc::channel();
        let (report, reports) = async_channel::unbounded();
        let worker = std::thread::spawn(move || super::super::write_workspace(rx, report));
        map.flush(&tx, true);
        let failed = reports.recv_blocking().unwrap();
        assert!(matches!(
            failed,
            super::super::WriteReport::Atlas(path, _) if path == file
        ));
        assert!(map.retry(&file));
        assert!(map.dirty.is_some());

        std::fs::remove_dir(&file).unwrap();
        map.flush(&tx, true);
        drop(tx);
        worker.join().unwrap();

        drop(map);
        let (_, saved) = storage::Store::open(home.path()).unwrap();
        assert_eq!(saved.camera.center, vec2(27., -9.));
    }
}
