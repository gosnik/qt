//! Immediate-mode project explorer and safe text editor.
//!
//! Disk access is deliberately kept out of egui's paint path.  `EditorFiles`
//! owns the security and optimistic-concurrency contract; qt-core owns live buffers.
//! This view tracks selection and turns its results into small UI notifications.

mod autosave;
pub(crate) mod changes;
mod context;
mod draft_preview;
mod find;
mod focus;
mod input_order;
mod ledger;
mod library;
mod logical;
mod navigator;
mod outline;
mod page;
mod rust_nav;
mod scene_notes;
mod software;
mod syntax;
#[cfg(any(feature = "editor-load-probe", test))]
mod viewport;
mod writer;
use qt_runtime::qt_extensions::workbench::{
    UiBinding, Workbench,
    script::{ActionKind, UiAction},
};
pub(crate) use writer::Guidance;
mod reading;
mod recovery;
pub(crate) use recovery::Checkpoint;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use qt_core::{
    artifacts::{ArtifactBinding, ArtifactStore, ContentRevision},
    documents::{DiskUpdate, Document, Documents, Revision, Save},
    editor_files::{EditorDirEntry, EditorFile, EditorFiles},
};

const EXTERNAL_CHECK_EVERY: Duration = Duration::from_secs(1);

// Only mutation callbacks advance the revision. Drawing an unchanged frame
// reads the shared string without copying it.
struct EditorBuffer<'a>(
    &'a mut Document,
    #[cfg(feature = "outline-probe")] Option<&'a mut outline::History>,
);
impl<'a> EditorBuffer<'a> {
    fn new(doc: &'a mut Document) -> Self {
        Self(
            doc,
            #[cfg(feature = "outline-probe")]
            None,
        )
    }
}

impl egui::TextBuffer for EditorBuffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        self.0.text()
    }
    fn insert_text(&mut self, text: &str, index: egui::text::CharIndex) -> usize {
        let before = self.0.revision();
        #[cfg(feature = "outline-probe")]
        let start = self
            .1
            .as_ref()
            .map(|_| self.byte_index_from_char_index(index).0);
        let count = self
            .0
            .edit(before, |s| s.insert_text(text, index))
            .unwrap_or_default();
        #[cfg(feature = "outline-probe")]
        if let (Some(history), Some(at)) = (&mut self.1, start) {
            history.record(before, self.0.revision(), at..at, text);
        }
        count
    }
    fn delete_char_range(&mut self, range: std::ops::Range<egui::text::CharIndex>) {
        let before = self.0.revision();
        #[cfg(feature = "outline-probe")]
        let removed = self.1.as_ref().map(|_| {
            self.byte_index_from_char_index(range.start).0
                ..self.byte_index_from_char_index(range.end).0
        });
        let _ = self.0.edit(before, |s| s.delete_char_range(range));
        #[cfg(feature = "outline-probe")]
        if let (Some(history), Some(bytes)) = (&mut self.1, removed) {
            history.record(before, self.0.revision(), bytes, "");
        }
    }
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<EditorBuffer<'static>>()
    }
}

// The IME publishes a screen-space caret. The editor painter and its
// clip rectangle are in layer coordinates, including in transformed docks.
fn preedit_panel(cursor: egui::Rect, bounds: egui::Rect, size: egui::Vec2) -> egui::Rect {
    let size = size.min(bounds.size());
    let x = cursor
        .left()
        .min(bounds.right() - size.x)
        .max(bounds.left());
    let below = cursor.bottom() + 3.;
    let above = cursor.top() - 3. - size.y;
    let y = if below + size.y <= bounds.bottom()
        || above < bounds.top() && cursor.center().y < bounds.center().y
    {
        below
    } else {
        above
    };
    let origin = egui::pos2(x, y.min(bounds.bottom() - size.y).max(bounds.top()));
    egui::Rect::from_min_size(origin, size)
}

/// TextEdit normally inserts preedit text into its TextBuffer and replaces
/// it on commit. Keep candidates out of project saves, revisions and undo.
fn document_field<L: Into<logical::Prepared>>(
    ui: &mut egui::Ui,
    id: egui::Id,
    buffer: &mut dyn egui::TextBuffer,
    mut layout: impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> L,
    configure: impl FnOnce(egui::TextEdit<'_>) -> egui::TextEdit<'_>,
) -> egui::text_edit::TextEditOutput {
    use egui::{Event, ImeEvent};
    input_order::before_edit(ui, id);
    let key = id.with("preedit");
    if ui.memory(|m| m.owns_ime_events(id)) {
        let mut update = None;
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    update = Some(text.clone());
                    false
                }
                Event::Ime(ImeEvent::Commit(_))
                | Event::PointerButton { pressed: true, .. }
                | Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => {
                    update = Some(String::new());
                    true
                }
                _ => true,
            })
        });
        if let Some(text) = update {
            ui.data_mut(|d| d.insert_temp(key, text));
        }
    }
    let moved = logical::Geometry::navigate(ui, id, buffer.as_str());
    let mut geometry = logical::Geometry::default();
    let mut mapped = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width| {
        geometry.attach(layout(ui, text, width).into())
    };
    let field = egui::TextEdit::multiline(buffer).layouter(&mut mapped);
    let mut response = configure(field).id(id).show(ui);
    geometry.correct(ui, &mut response);
    if moved && let Some(range) = response.cursor_range {
        ui.scroll_to_rect(
            response
                .galley
                .pos_from_cursor(range.primary)
                .translate(response.galley_pos.to_vec2()),
            None,
        );
    }
    geometry.remember(ui, id);
    if !response.response.response.has_focus() {
        ui.data_mut(|d| d.remove::<String>(key));
    } else if let Some(candidate) = ui.data(|d| d.get_temp::<String>(key))
        && !candidate.is_empty()
        && let Some(cursor) = ui.output(|o| o.ime.as_ref().map(|ime| ime.cursor_rect))
    {
        let cursor = ui
            .ctx()
            .layer_transform_from_global(ui.layer_id())
            .unwrap_or_default()
            * cursor;
        let bounds = ui.clip_rect().intersect(response.response.response.rect);
        let pad = egui::vec2(7., 4.);
        if bounds.intersects(cursor) && bounds.width() > 2. * pad.x && bounds.height() > 2. * pad.y
        {
            let ink = ui.visuals().text_color();
            let accent = ui.visuals().selection.stroke.color;
            let galley = ui.painter().layout(
                candidate,
                egui::FontId::proportional(15.),
                ink,
                bounds.width() - 2. * pad.x,
            );
            let rect = preedit_panel(cursor, bounds, galley.size() + 2. * pad);
            let painter = ui.painter().with_clip_rect(rect);
            painter.rect(
                rect,
                5.,
                ui.visuals().extreme_bg_color,
                egui::Stroke::new(1., accent),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, galley, ink);
        }
    }
    response
}

type SourceLease = dyn Send + Sync;
type SourceResolver = Box<dyn FnOnce(&Path) -> Result<(String, Arc<SourceLease>), String> + Send>;

enum SourceCheck {
    Revision(String),
    Index(String),
    Resolve(SourceResolver),
}

// Arc identity distinguishes two requests for the very same path. A disk
// generation guards against a save completing before an older load returns.
struct Load {
    line: Option<usize>,
    jump: Option<rust_nav::Jump>,
    require_clean: bool,
    path: PathBuf,
    disk_revision: Option<Revision>,
}

type ReadResult = (EditorFile, Result<ArtifactBinding, String>);

fn read_target(
    access: &EditorFiles,
    home: &qt_core::config::AgentHome,
    path: &Path,
    expected: Option<String>,
) -> Result<ReadResult, String> {
    let file = access.load(path).map_err(|e| e.to_string())?;
    if expected.is_some_and(|revision| qt_novel::writer_profile::digest(&file.contents) != revision)
    {
        return Err("Source changed. Refresh the results.".into());
    }
    let identity = ArtifactStore::open(home, access.root())
        .and_then(|store| store.bind(&file))
        .map_err(|e| e.to_string());
    Ok((file, identity))
}

struct OpenProject {
    access: EditorFiles,
    root: PathBuf,
    novel: Option<qt_novel::Book>,
    recovery: Option<recovery::Restored>,
}
enum Event {
    Opened(Box<Result<OpenProject, String>>),
    Listed(PathBuf, Result<Vec<EditorDirEntry>, String>),
    Loaded(Arc<Load>, Result<ReadResult, String>),
    BoundLoaded(
        Arc<Load>,
        ReadResult,
        std::sync::Weak<SourceLease>,
        tokio::sync::oneshot::Sender<()>,
    ),
    Saved(Arc<Save>, Result<ContentRevision, String>),
    Checked(PathBuf, Revision, Result<String, String>),
    Compare(Revision, Result<EditorFile, String>),
    SceneAdded(Result<(qt_novel::Book, PathBuf), String>),
    ProjectStarted(Result<qt_novel::Book, String>),
    Draft(Result<PathBuf, String>),
    BookChanged(Result<qt_novel::Book, String>),
}

/// Project file explorer and editor for the egui desktop shell.
pub struct Files {
    change_request: Option<changes::View>,
    pub focus_editor: bool,
    focus_mode: focus::Focus,
    keyboard_target: Option<crate::layouts::Pane>,
    engine: qt_core::Engine,
    tx: Sender<Event>,
    rx: crate::wake::Inbox<Event>,
    root: Option<PathBuf>,
    access: Option<EditorFiles>,
    entries: BTreeMap<PathBuf, Vec<EditorDirEntry>>,
    atlas_paths: std::sync::OnceLock<Vec<PathBuf>>,
    expanded: BTreeSet<PathBuf>,
    documents: Documents,
    recovery: recovery::Recovery,
    selected: Option<PathBuf>,
    // Activation history is independent of the visible strip.
    parked: Vec<PathBuf>,
    tab_order: Vec<PathBuf>,
    pending_load: Option<Arc<Load>>,
    pending_revisit: Option<PathBuf>,
    novel: Option<Arc<qt_novel::Book>>,
    metadata_pending: bool,
    scene_paths: HashMap<PathBuf, usize>,
    filter: String,
    scene_title: String,
    chapter_name: String,
    chapter_undo: Option<(Vec<String>, Vec<String>)>,
    reading: reading::Reading,
    page: page::Presentation,
    navigator: navigator::Navigator,
    outline: outline::Outline,
    name_history: Option<Arc<outline::group::History>>,
    symbols: software::Symbols,
    draft_preview: draft_preview::Preview,
    find: find::Find,
    navigation: rust_nav::Navigation,
    syntax: syntax::Syntax,
    #[cfg(feature = "editor-load-probe")]
    viewport: viewport::Viewport,
    notice: String,
    lookup_error: Option<(PathBuf, String)>,
    checking: usize,
    background_tab: usize,
    // Reserve before queuing work so a snapshot cannot overtake a requested save.
    writes: Arc<tokio::sync::RwLock<()>>,
    managed_profile: bool,
    writer: writer::Writer,
    context: context::ContextWindow,
    actions: Vec<UiAction>,
    pub(crate) binding: Option<UiBinding>,
    pub manage_packages: bool,
    pub request_twine: bool,
    pub find_another_file: Option<PathBuf>,
    last_external_check: Instant,
    last_document_edit: Option<Instant>,
    autosave: autosave::Autosave,
    notes: scene_notes::Notes,
}

#[derive(Clone)]
struct ChapterDrag(String);

impl Files {
    fn change_menu(&mut self, ui: &mut egui::Ui) {
        if self.engine.is_ssh_project() || self.engine.workspace_profile().is_some() {
            return;
        }
        for (view, label) in [
            (changes::View::Thread, "Thread changes"),
            (changes::View::Git, "Working tree"),
        ] {
            if ui.button(label).clicked() {
                self.change_request = Some(view);
                ui.close();
            }
        }
    }
    pub(crate) fn take_change_request(&mut self) -> Option<changes::View> {
        self.change_request.take()
    }

    pub fn software_symbols(&mut self, ui: &mut egui::Ui) {
        software::ui(self, ui);
    }
    pub fn new(engine: qt_core::Engine, persist: bool) -> Self {
        let (tx, rx) = async_channel::unbounded();
        let managed_profile = engine.workspace_profile().is_some();
        let mut result = Self {
            change_request: None,
            focus_editor: false,
            focus_mode: Default::default(),
            keyboard_target: None,
            documents: Documents::new(engine.cwd()),
            recovery: recovery::Recovery::new(persist),
            engine,
            tx,
            rx: rx.into(),
            root: None,
            access: None,
            entries: BTreeMap::new(),
            atlas_paths: Default::default(),
            expanded: BTreeSet::new(),
            selected: None,
            parked: Vec::new(),
            tab_order: Vec::new(),
            pending_load: None,
            pending_revisit: None,
            novel: None,
            metadata_pending: false,
            scene_paths: HashMap::new(),
            filter: String::new(),
            scene_title: String::new(),
            chapter_name: String::new(),
            chapter_undo: None,
            reading: Default::default(),
            page: Default::default(),
            navigator: Default::default(),
            outline: Default::default(),
            name_history: None,
            symbols: Default::default(),
            draft_preview: Default::default(),
            find: Default::default(),
            navigation: Default::default(),
            syntax: Default::default(),
            #[cfg(feature = "editor-load-probe")]
            viewport: Default::default(),
            notice: String::new(),
            lookup_error: None,
            checking: 0,
            background_tab: 0,
            writes: Default::default(),
            managed_profile,
            writer: Default::default(),
            context: Default::default(),
            actions: vec![],
            binding: None,
            manage_packages: false,
            request_twine: false,
            find_another_file: None,
            last_external_check: Instant::now(),
            last_document_edit: None,
            autosave: Default::default(),
            notes: Default::default(),
        };
        if result.engine.is_ssh_project() {
            result.notice =
                "Project files stay remote; the local SSH session-state folder is not editable."
                    .into();
        } else {
            result.open(result.engine.cwd().to_path_buf());
        }
        result
    }

    /// Opens a project asynchronously. A late result from an older project is
    /// harmless because opening clears the old editor state first.
    fn open(&mut self, path: PathBuf) {
        if self.engine.is_ssh_project() {
            self.notice =
                "Explorer is unavailable for remote projects; refusing to open local SSH state."
                    .into();
            return;
        }
        self.request_twine = false;
        self.hide_outline();
        self.name_history = None;
        self.hide_draft_preview();
        self.navigation.clear_session();
        self.syntax = Default::default();
        self.reading = Default::default();
        self.root = Some(path.clone());
        self.access = None;
        self.atlas_paths.take();
        self.entries.clear();
        self.expanded.clear();
        self.selected = None;
        self.parked.clear();
        self.tab_order.clear();
        self.pending_load = None;
        self.pending_revisit = None;
        self.novel = None;
        self.scene_paths.clear();
        self.notice = format!("Opening {}…", path.display());
        let home = self.recovery.enabled.then(|| self.engine.home().clone());
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let event = tokio::task::spawn_blocking(move || {
                let access = EditorFiles::open(&path).map_err(|e| e.to_string())?;
                let book = if path.join("novel.json").is_file() {
                    Some(qt_novel::Book::load(&path).map_err(|e| e.to_string())?)
                } else {
                    None
                };
                let recovery = home.map(|home| {
                    qt_core::documents::RecoveryStore::open(&home, &access)
                        .map_err(|e| format!("{e:#}"))
                });
                Ok(OpenProject {
                    access,
                    root: path,
                    novel: book,
                    recovery,
                })
            })
            .await
            .unwrap_or_else(|e| Err(format!("file worker stopped: {e}")));
            let _ = tx.send(Event::Opened(Box::new(event))).await;
        });
    }

    pub fn notebook_revision(&self) -> Option<Revision> {
        self.documents
            .get(Path::new("story/notes.json"))
            .map(Document::disk_revision)
    }

    pub(crate) fn open_documents(&self) -> &Documents {
        &self.documents
    }

    fn active(&self) -> Option<&Document> {
        self.documents.get(self.selected.as_ref()?)
    }
    fn show_document(&mut self, path: PathBuf, contents: String) {
        self.atlas_paths.take();
        self.documents.open(EditorFile {
            path: path.clone(),
            contents,
        });
        self.select_document(path);
    }
    fn select_document(&mut self, path: PathBuf) {
        if self.selected.as_ref() == Some(&path) {
            return;
        }
        if !self.tab_order.contains(&path) {
            self.tab_order.push(path.clone());
        }
        self.parked.retain(|p| p != &path);
        if let Some(previous) = self.selected.replace(path) {
            self.parked.push(previous);
        }
    }
    pub fn saving(&self) -> bool {
        self.documents.iter().any(Document::saving)
    }
    pub fn dirty(&self) -> bool {
        self.documents.iter().any(|d| d.dirty() || d.saving())
    }

    pub fn bind_tools(&mut self, workbench: &Workbench) {
        self.request_twine = false;
        self.hide_outline();
        self.name_history = None;
        self.hide_draft_preview();
        self.writer = Default::default();
        self.context = Default::default();
        self.notes = Default::default();
        self.binding = workbench.ui_binding();
        self.actions.clone_from(&workbench.registration.actions);
    }

    fn tool(&self, kind: ActionKind) -> Option<&UiAction> {
        self.actions.iter().find(|a| a.kind == kind)
    }

    pub fn searchable_scenes(&self) -> &[qt_novel::Scene] {
        self.tool(ActionKind::LinkScene)
            .and(self.novel.as_ref())
            .map_or(&[], |book| &book.scenes)
    }

    pub fn twine_tab(&self) -> Option<crate::layouts::Pane> {
        self.tool(ActionKind::Publishing)
            .map(|action| crate::layouts::Pane::Missing(format!("action:{}:twine", action.id)))
    }

    pub fn scene_action(&mut self, ui: &mut egui::Ui) {
        if self.selected_scene().is_some() {
            return;
        }
        let Some(path) = self.selected.as_ref().filter(|p| is_markdown(p)) else {
            return;
        };
        if let Some(link) = self.tool(ActionKind::LinkScene) {
            if ui.push_id(&link.id,|ui|ui.button("Add to manuscript")).inner.on_hover_text("Keep this file at its current path. Create the project manuscript index if needed.").clicked(){
                self.link(path.clone());
            }
        } else if ui
            .small_button("Add writing tools…")
            .on_hover_text(
                "Review the Novelist package to organize existing Markdown files as scenes.",
            )
            .clicked()
        {
            self.manage_packages = true;
        }
    }

    pub fn restore_assistant(&mut self, restricted: bool) {
        // Never clear a restriction installed by the runtime (including a
        // damaged manuscript). Layout state can only restrict on startup.
        if restricted && !self.managed_profile && !self.engine.is_ssh_project() {
            qt_runtime::novel::activate_writing(&self.engine);
        }
    }

    fn select_assistant(&self, fiction: bool) {
        if self.managed_profile || self.novel.is_some() || self.access.is_none() {
            return;
        }
        if fiction {
            qt_runtime::novel::activate_writing(&self.engine);
        } else {
            self.engine.clear_workspace_profile();
        }
    }

    pub fn assistant_profile(&self, ui: &mut egui::Ui, busy: bool) {
        let fiction = self.engine.workspace_profile().is_some();
        let managed = self.managed_profile || self.novel.is_some();
        let label = if managed {
            "Assistant · Manuscript"
        } else if fiction {
            "Assistant · Fiction"
        } else {
            "Assistant · Project tools"
        };
        ui.menu_button(label, |ui| {
            ui.set_max_width(275.);
            if managed {
                ui.label("Manuscript assistance uses read-only tools.");
                return;
            }
            ui.label("Applies to every conversation in this project.");
            if busy {
                ui.weak("Wait for running work to finish.");
            }
            ui.add_enabled_ui(!busy && self.access.is_some(), |ui| {
                if ui
                    .selectable_label(fiction, "Fiction · attached excerpts only")
                    .clicked()
                {
                    self.select_assistant(true);
                    ui.close();
                }
                if ui
                    .selectable_label(!fiction, "Use configured project tools")
                    .on_hover_text(
                        "Restores project tools, which can include file edits and commands.",
                    )
                    .clicked()
                {
                    self.select_assistant(false);
                    ui.close();
                }
            });
        });
    }

    pub fn manuscript_notice(&mut self, message: &str) {
        self.notice = message.lines().next().unwrap_or_default().to_owned();
    }

    pub fn editing_recently(&self) -> bool {
        self.last_document_edit
            .is_some_and(|edit| edit.elapsed() < Duration::from_millis(400))
    }

    pub fn status(&self) -> String {
        if self.saving() {
            return "Saving changes…".into();
        }
        if let Some(error) = &self.recovery.error {
            return error.clone();
        }
        if self.documents.iter().any(Document::conflict) {
            return "File changed on disk · Compare changes in Editor".to_owned();
        }
        if self.dirty() && !self.notice.starts_with("Save refused") {
            if self.notice.starts_with("Recovered") || self.notice.contains("unavailable drafts") {
                return self.notice.clone();
            }
            return "Unsaved changes".into();
        }
        if !self.notice.is_empty() {
            return self.notice.clone();
        }
        self.active()
            .map(|d| {
                let changed = if d.dirty() { " • modified" } else { "" };
                format!("{}{}", d.path().display(), changed)
            })
            .unwrap_or_else(|| "No file selected".into())
    }

    /// Request a guarded, atomic save. The buffer stays dirty on failure.
    pub fn save(&mut self) {
        if let Some(path) = self.selected.clone() {
            self.save_document(&path);
        }
    }
    pub fn save_all(&mut self) {
        let paths: Vec<_> = self
            .documents
            .iter()
            .filter(|d| d.dirty() || d.saving())
            .map(|d| d.path().to_owned())
            .collect();
        for path in paths {
            self.save_document(&path);
        }
    }

    pub fn has_versions(&self) -> bool {
        self.tool(ActionKind::Versions).is_some()
    }
    pub fn version_ready(&self) -> bool {
        !self.dirty() && self.writes.try_write().is_ok()
    }

    pub fn reserve_version(&self) -> Option<tokio::sync::OwnedRwLockWriteGuard<()>> {
        if self.dirty() {
            return None;
        }
        self.writes.clone().try_write_owned().ok()
    }

    pub(crate) fn save_document(&mut self, path: &Path) {
        let Some(doc) = self.documents.get_mut(path) else {
            return;
        };
        if doc.conflict() {
            self.notice = format!("Save refused · Compare changes to {} first", path.display());
            return;
        }
        if let Some(request) = doc.request_save() {
            self.dispatch_save(request);
        }
    }

    fn dispatch_save(&mut self, request: Arc<Save>) {
        let Some(access) = self.access.clone() else {
            self.apply(Event::Saved(request, Err("Project unavailable".into())));
            return;
        };
        let Ok(reservation) = self.writes.clone().try_read_owned() else {
            self.apply(Event::Saved(
                request,
                Err("Version operation in progress. Retry after it finishes.".into()),
            ));
            return;
        };
        let tx = self.tx.clone();
        self.notice = format!("Saving {}…", request.path().display());
        let job = recovery::PendingWrite {
            access,
            request,
            reservation,
            tx,
        };
        if self.recovery.store.is_some() {
            self.recovery.saves.push(job);
        } else {
            self.engine.spawn(async move {
                let _ = tokio::task::spawn_blocking(move || job.run()).await;
            });
        }
    }

    /// Check the active file and rotate through one inactive tab per tick.
    /// Disk revisions prevent a late read replacing an edit or a newer save.
    pub fn poll(&mut self, wake: &std::task::Waker) {
        while let Ok(event) = self.rx.poll(wake) {
            self.apply(event);
        }
        self.autosave_tick();
        if self.saving()
            || self.checking != 0
            || self.last_external_check.elapsed() < EXTERNAL_CHECK_EVERY
        {
            return;
        }
        let active = self
            .active()
            .map(|doc| (doc.path().to_owned(), doc.disk_revision()));
        let inactive = self
            .parked
            .get(self.background_tab % self.parked.len().max(1))
            .and_then(|path| self.documents.get(path))
            .map(|doc| (doc.path().to_owned(), doc.disk_revision()));
        self.background_tab = self.background_tab.wrapping_add(1);
        self.last_external_check = Instant::now();
        for (path, generation) in active.into_iter().chain(inactive) {
            self.check_file(path, generation);
        }
    }

    pub(crate) fn refresh_if_open(&mut self, path: std::path::PathBuf) {
        if let Some(doc) = self.documents.get(&path) {
            self.check_file(path, doc.disk_revision());
        }
    }

    fn check_file(&mut self, path: std::path::PathBuf, generation: Revision) {
        let Some(access) = self.access.clone() else {
            return;
        };
        self.checking += 1;

        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let checked_path = path.clone();
            let result = tokio::task::spawn_blocking(move || {
                access
                    .load(&checked_path)
                    .map(|f| f.contents)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("reload worker stopped: {e}")));
            let _ = tx.send(Event::Checked(path, generation, result)).await;
        });
    }

    pub fn request_focus(&mut self, editor: bool) {
        self.keyboard_target = Some(if editor {
            crate::layouts::Pane::Editor
        } else {
            crate::layouts::Pane::Explorer
        });
    }

    pub fn explorer(
        &mut self,
        ui: &mut egui::Ui,
        activity: &qt_runtime::qt_extensions::workbench::script::ActivityDescriptor,
        writing: bool,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("↻")
                .on_hover_text("Refresh project tree")
                .clicked()
            {
                self.refresh();
            }
            if activity.create.iter().any(|id| id == "new_draft")
                && ui
                    .small_button("New draft")
                    .on_hover_text("Create a plain Markdown file without adding a scene")
                    .clicked()
            {
                self.create_draft();
            }
        });
        if self
            .tool(ActionKind::NewScene)
            .is_some_and(|a| activity.create.contains(&a.id))
        {
            self.scene_menu(ui, "New scene");
        }
        if !writing {
            let filter =
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Filter files…"));
            if self.keyboard_target == Some(crate::layouts::Pane::Explorer) {
                filter.request_focus();
                self.keyboard_target = None;
            }
        }

        egui::ScrollArea::vertical()
            .id_salt("project-files")
            .show(ui, |ui| {
                if self.access.is_none() {
                    ui.spinner();
                    ui.label(&self.notice);
                    return;
                }
                if writing {
                    let mut navigator = std::mem::take(&mut self.navigator);
                    navigator.ui(ui, self, writing);
                    self.navigator = navigator;
                } else {
                    self.tree(ui, Path::new(""), 0);
                }
            });
    }

    pub fn editor(&mut self, ui: &mut egui::Ui, writing: bool) {
        if let Some((path, error)) = self.lookup_error.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                if ui.button("Find another file").clicked() {
                    self.find_another_file = Some(path);
                    self.lookup_error = None;
                }
                if ui.small_button("Dismiss").clicked() {
                    self.lookup_error = None;
                }
            });
        }
        if !writing || self.tab_order.len() > 1 {
            self.tabs(ui, writing);
        }
        if self.active().is_none() {
            self.overview(ui, writing, false);
            return;
        }
        let mut save = false;
        let label = ui
            .horizontal(|ui| {
                let path = self
                    .selected
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let crumb = self
                    .selected_scene()
                    .filter(|_| writing)
                    .map(|s| {
                        ["Manuscript", s.chapter.as_str(), s.title.as_str()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ›  ")
                    })
                    .unwrap_or_else(|| path.clone());
                let width = (ui.available_width() - if writing { 300. } else { 160. }).max(44.);
                let label = ui
                    .allocate_ui(egui::vec2(width, 22.), |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(crumb).weak().size(13.))
                                .truncate(),
                        )
                        .on_hover_text(path)
                    })
                    .inner;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(doc) = self.active() {
                        if doc.conflict() {
                            ui.colored_label(ui.visuals().warn_fg_color, "Conflict");
                        } else if doc.saving() {
                            ui.weak("Saving…");
                        } else if doc.dirty() {
                            save = ui
                                .button("Save •")
                                .on_hover_text("Unsaved changes · Ctrl S")
                                .clicked();
                        } else {
                            ui.colored_label(ui.visuals().hyperlink_color, "✓ Saved");
                        }
                    }
                    if let Some(doc) = self.active()
                        && doc.conflict()
                        && ui
                            .button("Compare changes")
                            .on_hover_text("File changed on disk")
                            .clicked()
                    {
                        self.compare_changes();
                    } else if writing {
                        ui.menu_button("Manuscript", |ui| {
                            if ui.button("Find and replace    Ctrl F").clicked() {
                                self.find.requested = true;
                                ui.close();
                            }
                            self.scene_action(ui);
                            self.writer_button(ui, "Analyze writer style");
                            self.story_button(ui);
                            self.outline_button(ui);
                            self.change_menu(ui);
                        });
                        if ui.available_width() > 106. {
                            self.preview_button(ui);
                        }
                    } else {
                        ui.menu_button("Review", |ui| self.change_menu(ui));
                    }
                });
                if let Some(doc) = self.active()
                    && let Some(id) = doc.artifact()
                {
                    let revision = doc.baseline().map_or("Unrecorded", ContentRevision::as_str);
                    label
                        .clone()
                        .on_hover_text(format!("Artifact  {id}\nDisk baseline  {revision}"));
                }
                label.id
            })
            .inner;
        if save {
            self.save();
        }
        ui.separator();
        self.rust_navigation(ui);
        self.find_replace(ui);
        if !writing
            && self.selected.as_deref().is_some_and(is_markdown)
            && (self.has_writer_style()
                || self.tool(ActionKind::StoryContext).is_some()
                || self.tool(ActionKind::DraftPreview).is_some()
                || self.tool(ActionKind::Outline).is_some())
        {
            ui.horizontal_wrapped(|ui| {
                self.outline_button(ui);
                self.writer_button(ui, "Analyze writer style");
                self.story_button(ui);
                self.preview_button(ui);
            });
        }
        if writing {
            self.reading_surface(ui, label);
        } else {
            self.edit_surface(ui, false, label);
        }
    }

    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected.clone()
    }

    /// Paths already known to the explorer/editor, suitable for lightweight
    /// atlas indexing. This deliberately never touches disk.
    pub fn atlas_paths(&self) -> &[PathBuf] {
        self.atlas_paths.get_or_init(|| {
            // Explorer order stays stable across tab switches. Also include
            // open documents whose directories haven't been expanded.
            let mut extra: BTreeSet<_> = self.documents.iter().map(Document::path).collect();
            let mut paths = Vec::new();
            for entry in self.entries.values().flatten() {
                if !entry.is_dir && entry.path.is_relative() {
                    extra.remove(entry.path.as_path());
                    paths.push(entry.path.clone());
                }
            }
            paths.extend(
                extra
                    .into_iter()
                    .filter(|p| p.is_relative())
                    .map(Path::to_owned),
            );
            paths
        })
    }

    pub fn atlas_selection(&self) -> Option<[usize; 2]> {
        let path = self.selected.as_ref()?;
        self.recovery.cursors.get(path).copied()
    }

    /// Restore a character range and arrange for the editor to reveal it on
    /// its next focused frame.
    pub fn restore_atlas_selection(&mut self, span: [usize; 2]) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let Some(doc) = self.documents.get(&path) else {
            return;
        };
        let end = doc.text().chars().count();
        let span = [span[0].min(end), span[1].min(end)];
        self.recovery.cursors.insert(path.clone(), span);
        self.recovery.restore.insert(path);
        self.leave_focus();
        self.keyboard_target = Some(crate::layouts::Pane::Editor);
    }

    pub fn revisiting(&self, path: &Path) -> bool {
        self.pending_revisit.as_deref() == Some(path)
            || self
                .pending_load
                .as_ref()
                .is_some_and(|job| job.path == path)
    }

    /// A worker result cannot change tabs or select a newer revision.
    fn reveal_anchor(&mut self, anchor: qt_core::documents::DocumentAnchor) -> bool {
        let Some(span) = self.active().and_then(|doc| anchor.resolve(doc)) else {
            return false;
        };
        self.restore_atlas_selection(span);
        self.focus_editor = true;
        true
    }

    /// Evidence links may select an existing buffer only. Never queue a read
    /// or a later navigation that could apply the range to a different tab.
    pub(crate) fn reveal_open_range(&mut self, path: &Path, span: [usize; 2]) -> bool {
        if self.access.is_none() || self.documents.get(path).is_none() {
            return false;
        }
        self.revisit(path);
        self.restore_atlas_selection(span);
        self.focus_editor = true;
        true
    }

    pub fn revisit(&mut self, path: &Path) {
        if self.access.is_none() && self.root.is_some() {
            self.pending_revisit = Some(path.to_owned());
            return;
        }
        if self.documents.get(path).is_some() {
            self.pending_load = None;
            self.select_document(path.to_owned());
        } else {
            self.load(path.to_owned());
        }
        self.request_focus(true);
    }

    fn edit_surface(&mut self, ui: &mut egui::Ui, writing: bool, label: egui::Id) {
        if let Some(doc) = self
            .selected
            .as_ref()
            .and_then(|path| self.documents.get_mut(path))
        {
            if !writing {
                self.reading
                    .zoom_at(ui, ui.available_rect_before_wrap(), false);
            }
            let area = ui.available_size();
            let id = egui::Id::new(("document", doc.id(), doc.session()));
            let path = doc.path().to_owned();
            if self.keyboard_target == Some(crate::layouts::Pane::Editor) {
                ui.memory_mut(|m| m.request_focus(id));
                self.keyboard_target = None;
            }
            // egui collapses selections on blur. Restore the range only once
            // the editor owns input again, before it handles the next key.
            let focused = ui.memory(|m| m.owns_ime_events(id));
            let restored = if focused && self.recovery.restore.remove(&path) {
                self.recovery.cursors.get(&path).copied()
            } else {
                None
            };
            let formatted = writing && is_markdown(&path) && !self.page.source;
            let selection = self.recovery.cursors.get(&path).copied().unwrap_or([0; 2]);
            if !formatted {
                page::source_mode(ui, id, selection);
            }
            if !formatted && let Some([anchor, head]) = restored {
                let count = doc.text().chars().count();
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(anchor.min(count)),
                        egui::text::CCursor::new(head.min(count)),
                    )));
                state.store(ui.ctx(), id);
            }
            let history_selection = if formatted {
                None
            } else {
                page::source_history(ui, id, doc)
            };
            let restored = history_selection.or(restored);
            // The References button can wrap the toolbar on the next frame.
            // Center a footnote jump so it clears that change in page height.
            let note_jump = self.page.note_target.take() == Some((id, doc.revision(), selection))
                && formatted
                && restored.is_some();
            egui::ScrollArea::vertical()
                // Jump directly to the requested caret instead of laying out
                // intermediate pages of large sources. Wheel and drag input
                // are independent of programmatic scroll-to-rect animation.
                .animated(
                    !note_jump
                        && (writing
                            || doc.text().len() <= qt_runtime::qt_index::highlight::MAX_BYTES),
                )
                .id_salt(id)
                .show_viewport(ui, |ui, _visible| {
                    static PROFILE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
                        std::env::var_os("QT_EDITOR_TIMINGS").is_some()
                    });
                    let start = (*PROFILE).then(Instant::now);
                    #[cfg(target_os = "linux")]
                    let prior_revision = doc.revision();
                    let (output, page) = if formatted {
                        let result =
                            self.page
                                .edit(ui, id, doc, area, selection, restored.is_some());
                        if result.field.response.response.changed() {
                            self.recovery.cursors.insert(path.clone(), result.selection);
                        }
                        (result.field, Some(result.page))
                    } else {
                        #[cfg(feature = "editor-load-probe")]
                        let probe = std::env::var_os("QT_EDITOR_VIEWPORT").is_some()
                            && self.viewport.eligible(doc);
                        #[cfg(feature = "editor-load-probe")]
                        let page = (probe
                            && !writing
                            && std::env::var_os("QT_EDITOR_NO_PAGES").is_none()
                            && doc.text().len() > qt_runtime::qt_index::highlight::MAX_BYTES)
                            .then(|| self.viewport.source_page(doc.session(), _visible.top()));
                        #[cfg(not(feature = "editor-load-probe"))]
                        let page = None;
                        #[cfg(feature = "editor-load-probe")]
                        if start.is_some() && doc.text().len() > 512 * 1024 {
                            eprintln!("qt large source viewport {probe} paged {}", page.is_some());
                        }
                        let spans = if writing {
                            &[][..]
                        } else {
                            self.syntax.prepare(ui, &self.engine, doc, page)
                        };
                        let mut layout = syntax::layouter(doc.revision_marker(), spans);
                        #[cfg(feature = "editor-load-probe")]
                        let mut virtual_layout = {
                            let session = doc.session();
                            let valid = doc.revision_marker();
                            let viewport = &mut self.viewport;
                            move |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
                                let current = if valid.strong_count() == 0 {
                                    &[][..]
                                } else {
                                    spans
                                };
                                viewport.layout(
                                    ui,
                                    text.as_str(),
                                    width,
                                    viewport::View {
                                        session,
                                        writing,
                                        visible: _visible,
                                        spans: current,
                                    },
                                )
                            }
                        };
                        let mut buffer = EditorBuffer::new(doc);
                        #[cfg(feature = "outline-probe")]
                        {
                            buffer.1 = self.outline.history.as_mut();
                        }
                        let layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width| {
                            #[cfg(feature = "editor-load-probe")]
                            if probe {
                                static CONFIRM: std::sync::Once = std::sync::Once::new();
                                CONFIRM.call_once(|| {
                                    if std::env::var_os("QT_EDITOR_VIEWPORT_TRACE").is_some() {
                                        eprintln!("qt editor viewport layout active");
                                    }
                                });
                                return virtual_layout(ui, text, width);
                            }
                            logical::Prepared::document(
                                ui,
                                id,
                                if !spans.is_empty() {
                                    layout(ui, text, width)
                                } else {
                                    logical::plain(ui, text, width, writing)
                                },
                            )
                        };
                        let output = document_field(ui, id, &mut buffer, layouter, |field| {
                            let field = field.desired_width(area.x).min_size(area);
                            if writing {
                                field
                            } else {
                                field.code_editor().lock_focus(true)
                            }
                        });
                        (output, None)
                    };
                    #[cfg(target_os = "linux")]
                    if doc.revision() != prior_revision {
                        crate::phase_trace::document_changed();
                    }
                    // Start the revision-bound worker during the edited frame
                    // so the result can share the next scheduled paint.
                    if !writing
                        && output.response.response.changed()
                        && doc.text().len() <= qt_runtime::qt_index::highlight::MAX_BYTES
                    {
                        self.syntax.prepare(ui, &self.engine, doc, None);
                    }
                    self.outline
                        .story_hover(&output, doc.revision(), page.as_deref());
                    self.find.highlight(
                        ui,
                        &output,
                        self.recovery.cursors.get(&path).copied(),
                        page.as_deref(),
                    );
                    // TextEdit only scrolls when it observes a cursor change during
                    // its own pass. A restored bookmark is installed just before
                    // that pass, so reveal its primary cursor explicitly once.
                    let caret_rect = || {
                        output.cursor_range.map(|range| {
                            output.galley.pos_from_cursor(range.primary).translate(
                                output.galley_pos.to_vec2()
                                    - egui::vec2(output.galley.rect.left(), 0.),
                            )
                        })
                    };
                    let response = output.response.response.labelled_by(label);
                    let previous = self.navigation.shrinking_view(id, _visible);
                    if restored.is_some()
                        && let Some(cursor) = caret_rect()
                    {
                        ui.scroll_to_rect(cursor, note_jump.then_some(egui::Align::Center));
                    } else if let Some(previous) = previous
                        && response.has_focus()
                        && let Some(cursor) = caret_rect()
                    {
                        let bottom = cursor.bottom() - ui.min_rect().top();
                        if bottom > _visible.bottom() && bottom <= previous.bottom() {
                            ui.scroll_to_rect_animation(
                                cursor,
                                None,
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                    }
                    if writing
                        && is_markdown(&path)
                        && self.reading.typewriter()
                        && response.has_focus()
                    {
                        if let Some(range) = output.cursor_range {
                            let caret = (doc.revision(), range.primary.index.0);
                            if self.reading.last_caret != Some(caret) {
                                self.reading.last_caret = Some(caret);
                                let rect = output.galley.pos_from_cursor(range.primary).translate(
                                    output.galley_pos.to_vec2()
                                        - egui::vec2(output.galley.rect.left(), 0.),
                                );
                                ui.scroll_to_rect(rect, Some(egui::Align::Center));
                            }
                        }
                    } else {
                        self.reading.last_caret = None;
                    }
                    if !response.has_focus() {
                        self.recovery.restore.insert(path.clone());
                    } else if let Some(range) =
                        egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range())
                    {
                        self.recovery.restore.remove(&path);
                        self.recovery.cursors.insert(path.clone(), {
                            let visible = [range.secondary.index.0, range.primary.index.0];
                            page.as_ref().map_or(visible, |p| p.selection(visible))
                        });
                    }
                    if response.changed() || history_selection.is_some() {
                        self.last_document_edit = Some(Instant::now());
                        if writing {
                            ui.ctx()
                                .data_mut(|d| d.insert_temp("quiet-writing".into(), true));
                        }
                        if writing && is_markdown(&path) && self.reading.autosave_enabled() {
                            self.autosave.note_edit(&path, doc.revision());
                        }
                        if let Some(start) = start {
                            eprintln!("qt editor widget {} us", start.elapsed().as_micros());
                        }
                    }
                });
        } else {
            ui.centered_and_justified(|ui| {
                ui.label("Choose a text file from Explorer");
            });
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui, writing: bool) {
        let Some(active) = self.selected.as_ref() else {
            return;
        };
        let mut choose = None;
        let mut close_active = false;
        let mut names = HashMap::new();
        let titles: Vec<_> = self
            .tab_order
            .iter()
            .map(|path| {
                let title = self
                    .scene_paths
                    .get(path)
                    .filter(|_| writing)
                    .and_then(|index| self.novel.as_ref()?.scenes.get(*index))
                    .map(|scene| scene.title.as_str())
                    .filter(|title| !title.trim().is_empty())
                    .map(std::borrow::Cow::Borrowed)
                    .unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy());
                *names.entry(title.clone()).or_insert(0usize) += 1;
                title
            })
            .collect();
        ui.horizontal_wrapped(|ui| {
            for (path, title) in self.tab_order.iter().zip(titles) {
                let mut label = if names[&title] > 1 {
                    if writing && self.scene_paths.contains_key(path) {
                        format!("{title} · {}", path.display())
                    } else {
                        path.display().to_string()
                    }
                } else {
                    title.into_owned()
                };
                if self.documents.get(path).is_some_and(Document::conflict) {
                    label.push_str(" · Conflict");
                } else if self.documents.get(path).is_some_and(Document::dirty) {
                    label.push_str(" •");
                }
                if ui
                    .selectable_label(path == active, label)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                    && path != active
                {
                    choose = Some(path.clone());
                }
            }
            close_active = ui
                .small_button("×")
                .on_hover_text(format!("Close active tab · {}", active.display()))
                .clicked();
        });
        if let Some(path) = choose {
            self.pending_load = None;
            self.select_document(path);
        } else if close_active {
            self.close_active();
        }
    }

    pub(crate) fn restore_recent(&mut self, paths: &[PathBuf]) {
        self.reading.closed.clear();
        for path in paths {
            if !path.as_os_str().is_empty()
                && path
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
                && !self.reading.closed.contains(path)
            {
                self.reading.closed.push(path.clone());
                if self.reading.closed.len() == 8 {
                    break;
                }
            }
        }
    }

    pub(crate) fn recently_closed(&self) -> &[PathBuf] {
        &self.reading.closed
    }

    fn close_active(&mut self) {
        #[cfg(feature = "editor-load-probe")]
        let closing = self
            .selected
            .as_deref()
            .and_then(|path| self.documents.get(path))
            .map(Document::session);
        if let Some(path) = &self.selected
            && !self.documents.close(path)
        {
            self.notice = "Save changes before closing this tab.".into();
            return;
        }
        #[cfg(feature = "editor-load-probe")]
        if let Some(session) = closing {
            self.viewport.forget(session);
        }
        if let Some(path) = &self.selected {
            self.atlas_paths.take();
            self.reading.closed.retain(|p| p != path);
            self.reading.closed.insert(0, path.clone());
            self.reading.closed.truncate(8);
            self.tab_order.retain(|tab| tab != path);
            self.recovery.cursors.remove(path);
            self.recovery.restore.remove(path);
        }
        self.pending_load = None;
        self.selected = self.parked.pop();
    }

    fn refresh(&mut self) {
        self.atlas_paths.take();
        self.entries.clear();
        self.list(PathBuf::new());
        for path in self.expanded.clone() {
            self.list(path);
        }
    }

    pub(crate) fn create_draft(&mut self) {
        let Some(access) = &self.access else { return };
        let access = access.clone();
        let Ok(reservation) = self.writes.clone().try_read_owned() else {
            self.notice = "Version operation in progress. Retry after it finishes.".into();
            return;
        };
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _reservation = reservation;
                access.create_draft().map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("draft worker stopped: {e}")));
            let _ = tx.send(Event::Draft(result)).await;
        });
    }

    fn list(&self, path: PathBuf) {
        let Some(access) = &self.access else { return };
        let access = access.clone();
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let listed_path = path.clone();
            let result = tokio::task::spawn_blocking(move || {
                access.list_dir(&listed_path).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("directory worker stopped: {e}")));
            let _ = tx.send(Event::Listed(path, result)).await;
        });
    }

    fn load(&mut self, path: PathBuf) {
        self.load_checked(path, None);
    }

    pub(crate) fn load_checked(&mut self, path: PathBuf, expected: Option<String>) {
        self.load_target(path, expected, None, None);
    }

    pub fn open_chat_line(&mut self, path: PathBuf, line: usize) {
        self.load_target(path, None, None, Some(line));
    }

    pub(crate) fn load_checked_line(&mut self, path: PathBuf, revision: String, line: usize) {
        self.load_target(path, Some(revision), None, Some(line));
    }

    fn load_target(
        &mut self,
        path: PathBuf,
        expected: Option<String>,
        jump: Option<rust_nav::Jump>,
        line: Option<usize>,
    ) {
        self.load_guarded(path, expected.map(SourceCheck::Revision), jump, line)
    }

    pub(crate) fn open_index_line(&mut self, path: PathBuf, line: usize, stamp: String) {
        self.load_guarded(path, Some(SourceCheck::Index(stamp)), None, Some(line))
    }

    /// Resolve an author-approved source on the same worker as the guarded
    /// read. A newer navigation cancels delivery even during resolution.
    pub(crate) fn open_bound_source(
        &mut self,
        path: PathBuf,
        resolve: impl FnOnce(&Path) -> Result<(String, Arc<SourceLease>), String> + Send + 'static,
    ) {
        self.load_guarded(
            path,
            Some(SourceCheck::Resolve(Box::new(resolve))),
            None,
            None,
        );
    }

    fn load_guarded(
        &mut self,
        path: PathBuf,
        check: Option<SourceCheck>,
        jump: Option<rust_nav::Jump>,
        line: Option<usize>,
    ) {
        self.focus_editor = true;
        let Some(access) = &self.access else { return };
        self.lookup_error = None;
        let requested = Arc::new(Load {
            line,
            jump,
            require_clean: check.is_some(),
            disk_revision: self.documents.get(&path).map(Document::disk_revision),
            path: path.clone(),
        });
        self.pending_load = Some(requested.clone());
        let access = access.clone();
        let tx = self.tx.clone();
        let home = self.engine.home().clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let mut lease = None;
                let (expected, stamp) = match check {
                    Some(SourceCheck::Revision(hash)) => (Some(hash), None),
                    Some(SourceCheck::Index(stamp)) => (None, Some(stamp)),
                    Some(SourceCheck::Resolve(resolve)) => {
                        let (hash, guard) = resolve(access.root())?;
                        lease = Some(guard);
                        (Some(hash), None)
                    }
                    None => (None, None),
                };
                let loaded = read_target(&access, &home, &path, expected)?;
                if let Some(stamp) = stamp {
                    let hash = qt_runtime::qt_index::util::fnv1a64(loaded.0.contents.as_bytes());
                    if stamp != format!("fnv1a64:{hash:016x}") {
                        return Err("Indexed source changed. Refresh the project index.".to_owned());
                    }
                }
                Ok((loaded, lease))
            })
            .await
            .unwrap_or_else(|e| Err(format!("load worker stopped: {e}")));
            match result {
                Ok((loaded, Some(lease))) => {
                    // Keep the grant through delivery, but never pin the project
                    // indefinitely when a suspended window stops polling.
                    let (ack, received) = tokio::sync::oneshot::channel();
                    let event = Event::BoundLoaded(requested, loaded, Arc::downgrade(&lease), ack);
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), async {
                        if tx.send(event).await.is_ok() {
                            let _ = received.await;
                        }
                    })
                    .await;
                    drop(lease);
                }
                result => {
                    let _ = tx
                        .send(Event::Loaded(requested, result.map(|(file, _)| file)))
                        .await;
                }
            }
        });
    }

    fn tree(&mut self, ui: &mut egui::Ui, directory: &Path, depth: usize) {
        let entries = self.entries.get(directory).cloned().unwrap_or_default();
        for entry in entries {
            if !self.filter.is_empty()
                && !entry.is_dir
                && !entry
                    .path
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&self.filter.to_lowercase())
            {
                continue;
            }
            ui.horizontal(|ui| {
                ui.add_space((depth * 14) as f32);
                if entry.is_dir {
                    let expanded = self.expanded.contains(&entry.path);
                    if ui.small_button(if expanded { "-" } else { "+" }).clicked() {
                        if expanded {
                            self.expanded.remove(&entry.path);
                        } else {
                            self.expanded.insert(entry.path.clone());
                            self.list(entry.path.clone());
                        }
                    }
                    ui.label(format!("📁 {}", entry.name));
                } else {
                    let selected = self.selected.as_ref() == Some(&entry.path);
                    let linked = self.tool(ActionKind::LinkScene).is_some() && self.scene_paths.contains_key(&entry.path);
                    let row = ui.selectable_label(
                        selected,
                        format!("{}  {}", if linked { "¶" } else { "📄" }, entry.name),
                    );
                    if row.clicked() {
                        self.load(entry.path.clone());
                    }
                    if is_markdown(&entry.path) && !linked {
                        row.context_menu(|ui| {
                            let link=self.tool(ActionKind::LinkScene);
                            if ui.button(link.map_or("Add writing tools…", |_| "Add to manuscript")).on_hover_text("Record this file at its current path and create a manuscript index if needed.").clicked() {
                                if link.is_none(){self.manage_packages=true;ui.close();return;}
                                self.link(entry.path.clone());
                                ui.close();
                            }
                        });
                    }
                }
            });
            if entry.is_dir && self.expanded.contains(&entry.path) {
                self.tree(ui, &entry.path, depth + 1);
            }
        }
    }

    fn novel_controls(&mut self, ui: &mut egui::Ui) {
        let Some(book) = self.novel.clone() else {
            return;
        };
        let can_manage = self.tool(ActionKind::Chapters).is_some();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Manuscript");
        });
        let filter = self.filter.to_lowercase();
        // Preserve the manuscript's chapter order, including unassigned scenes.
        let mut chapters: Vec<(&str, Vec<&qt_novel::Scene>)> = Vec::new();
        for scene in &book.scenes {
            if let Some((_, scenes)) = chapters.iter_mut().find(|(name, _)| *name == scene.chapter)
            {
                scenes.push(scene);
            } else {
                chapters.push((&scene.chapter, vec![scene]));
            }
        }
        if !self.metadata_pending
            && self
                .chapter_undo
                .as_ref()
                .is_some_and(|(before, _)| book.scenes.iter().map(|s| &s.id).eq(before.iter()))
        {
            self.chapter_undo = None;
        }
        if can_manage && self.chapter_undo.is_some() {
            let can_undo = self
                .chapter_undo
                .as_ref()
                .is_some_and(|(_, after)| book.scenes.iter().map(|s| &s.id).eq(after.iter()));
            if ui
                .add_enabled(
                    can_undo && !self.metadata_pending,
                    egui::Button::new("Undo chapter move"),
                )
                .on_disabled_hover_text("Scene order changed or a manuscript update is pending")
                .clicked()
            {
                self.undo_chapter_move();
            }
        }
        if can_manage && let Some(scene) = self.selected_scene() {
            Self::form_menu("Move selected scene to chapter").ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.chapter_name).hint_text("Chapter name"),
                );
                if ui.button("Move scene").clicked() {
                    self.assign_chapter(scene.id);
                    ui.close();
                }
            });
        }
        let row_scope = ui.make_persistent_id("files-scene-focus");
        let height = crate::views::scene_row_height(ui);
        ui.push_id("chapter-outline", |ui| {
            for (chapter_index, (chapter, scenes)) in chapters.iter().enumerate() {
                let visible = scenes.iter().any(|scene| {
                    filter.is_empty()
                        || scene.title.to_lowercase().contains(&filter)
                        || chapter.to_lowercase().contains(&filter)
                });
                if !visible {
                    continue;
                }
                let label = if chapter.is_empty() {
                    "Unassigned scenes"
                } else {
                    chapter
                };
                ui.push_id(("chapter", chapter), |ui| {
                    let header = ui
                        .add(
                            egui::Button::new(egui::RichText::new(label).strong())
                                .frame(false)
                                .sense(if can_manage {
                                    egui::Sense::click_and_drag()
                                } else {
                                    egui::Sense::hover()
                                }),
                        )
                        .on_hover_text(if can_manage {
                            "Drag to move the chapter"
                        } else {
                            "Chapter"
                        });
                    if can_manage {
                        header.dnd_set_drag_payload(ChapterDrag(chapter.to_string()));
                        Self::form_menu("Rename chapter…").ui(ui, |ui| {
                            let key = ui.make_persistent_id("chapter-rename");
                            let mut name = ui
                                .data(|d| d.get_temp::<String>(key))
                                .unwrap_or_else(|| chapter.to_string());
                            ui.add(egui::TextEdit::singleline(&mut name).hint_text("Chapter name"));
                            ui.data_mut(|d| d.insert_temp(key, name.clone()));
                            let trimmed = name.trim();
                            let valid = !trimmed.is_empty()
                                && trimmed != *chapter
                                && !chapters.iter().any(|(other, _)| *other == trimmed);
                            if ui
                                .add_enabled(
                                    valid && !self.metadata_pending,
                                    egui::Button::new("Rename chapter"),
                                )
                                .clicked()
                            {
                                let source = chapter.to_string();
                                let target = trimmed.to_owned();
                                let members =
                                    scenes.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
                                self.manuscript_change(move |book| {
                                    anyhow::ensure!(
                                        !book.scenes.iter().any(|s| s.chapter == target),
                                        "A chapter with that name already exists"
                                    );
                                    anyhow::ensure!(
                                        book.scenes
                                            .iter()
                                            .filter(|s| s.chapter == source)
                                            .map(|s| &s.id)
                                            .eq(members.iter()),
                                        "Chapter membership changed. Reload before renaming."
                                    );
                                    for scene in &mut book.scenes {
                                        if scene.chapter == source {
                                            scene.chapter.clone_from(&target);
                                        }
                                    }
                                    Ok(())
                                });
                                ui.data_mut(|d| d.remove::<String>(key));
                                ui.close();
                            }
                        });
                    }
                    if header
                        .dnd_hover_payload::<ChapterDrag>()
                        .is_some_and(|p| p.0 != *chapter)
                    {
                        ui.painter().line_segment(
                            [header.rect.left_bottom(), header.rect.right_bottom()],
                            egui::Stroke::new(2., ui.visuals().selection.stroke.color),
                        );
                    }
                    if can_manage
                        && let Some(source) = header.dnd_release_payload::<ChapterDrag>()
                        && source.0 != *chapter
                    {
                        self.queue_chapter_move(source.0.clone(), chapter.to_string());
                    }
                    if can_manage && chapters.len() > 1 {
                        ui.menu_button("Move chapter…", |ui| {
                            if ui
                                .add_enabled(
                                    chapter_index > 0,
                                    egui::Button::new("Move up").small(),
                                )
                                .on_hover_text("Move chapter up")
                                .clicked()
                            {
                                self.queue_chapter_move(
                                    chapter.to_string(),
                                    chapters[chapter_index - 1].0.to_owned(),
                                );
                            }
                            if ui
                                .add_enabled(
                                    chapter_index + 1 < chapters.len(),
                                    egui::Button::new("Move down").small(),
                                )
                                .on_hover_text("Move chapter down")
                                .clicked()
                            {
                                self.queue_chapter_move(
                                    chapter.to_string(),
                                    chapters[chapter_index + 1].0.to_owned(),
                                );
                            }
                        });
                    }
                    for scene in scenes.iter().filter(|scene| {
                        filter.is_empty()
                            || scene.title.to_lowercase().contains(&filter)
                            || chapter.to_lowercase().contains(&filter)
                    }) {
                        let title = if scene.status.is_empty() {
                            scene.title.clone()
                        } else {
                            format!("{} · {}", scene.title, scene.status)
                        };
                        let width = ui.available_width().max(24.);
                        let row = ui
                            .scope_builder(
                                egui::UiBuilder::new().id(row_scope.with(&scene.id)),
                                |ui| {
                                    ui.add_sized(
                                        [width, height],
                                        egui::Button::selectable(
                                            self.selected.as_ref() == Some(&scene.path()),
                                            title,
                                        )
                                        .truncate(),
                                    )
                                },
                            )
                            .inner
                            .on_hover_text("Open scene. Alt+↑/Alt+↓ moves it within this chapter.");
                        if row.clicked() {
                            row.request_focus();
                            self.focus_editor = true;
                            if self.selected.as_ref() != Some(&scene.path()) {
                                self.load(scene.path());
                            }
                        }
                        let up = can_manage
                            && row.has_focus()
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp)
                            });
                        let down = can_manage
                            && row.has_focus()
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)
                            });
                        if can_manage && (up || down) {
                            self.move_scene(scene.id.clone(), up);
                        }
                    }
                });
            }
        });
    }

    pub fn selected_scene(&self) -> Option<qt_novel::Scene> {
        let path = self.selected.as_ref()?.clone();
        let index = *self.scene_paths.get(&path)?;
        self.novel.as_ref()?.scenes.get(index).cloned()
    }

    /// Atomically install a new manifest snapshot and the lookup table used by
    /// explorer rows. The `Arc` remains stable for the lifetime of this
    /// snapshot, so other panes can cheaply detect replacements by identity.
    fn replace_book(&mut self, book: Option<qt_novel::Book>) {
        self.scene_paths.clear();
        self.novel = book.map(|book| {
            self.scene_paths.extend(
                book.scenes
                    .iter()
                    .enumerate()
                    .map(|(index, scene)| (scene.path(), index)),
            );
            Arc::new(book)
        });
    }

    /// Applies a small manifest mutation on the file worker.  The explorer
    /// remains the sole owner of the live book so manuscript tools cannot
    /// replace a dirty prose buffer with a stale copy.
    pub fn manuscript_change(
        &mut self,
        work: impl FnOnce(&mut qt_novel::Book) -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.tool(ActionKind::Chapters).is_none() {
            return;
        }
        let Some(expected) = self.novel.clone() else {
            return;
        };
        let Some(root) = self.root.clone() else {
            return;
        };
        let Ok(reservation) = self.writes.clone().try_read_owned() else {
            self.notice = "Version operation in progress. Retry after it finishes.".into();
            return;
        };
        if self.metadata_pending {
            self.notice =
                "Manuscript update in progress. Wait for refresh before trying again.".into();
            return;
        }
        self.metadata_pending = true;
        let authorize =
            crate::manuscript::authorize(&self.engine, &self.binding, ActionKind::Chapters);
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _lease = authorize()?;
                let _reservation = reservation;
                qt_novel::with_book_lock(&root, |root| {
                    let mut book = qt_novel::Book::load(root)?;
                    anyhow::ensure!(
                        &book == expected.as_ref(),
                        "Manuscript changed. Reload before editing metadata."
                    );
                    work(&mut book)?;
                    book.save(root)?;
                    Ok(book)
                })
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("manuscript worker stopped: {e}")));
            let _ = tx.send(Event::BookChanged(result)).await;
        });
    }

    /// Reorder one scene through the same package lease and optimistic
    /// manifest check as every other manuscript mutation.
    pub fn move_scene(&mut self, id: String, up: bool) {
        self.manuscript_change(move |book| {
            let at = book
                .scenes
                .iter()
                .position(|scene| scene.id == id)
                .ok_or_else(|| anyhow::anyhow!("Scene no longer exists"))?;
            let next = at
                .checked_add_signed(if up { -1 } else { 1 })
                .filter(|index| *index < book.scenes.len())
                .ok_or_else(|| anyhow::anyhow!("Scene already at the end of the list"))?;
            anyhow::ensure!(
                book.scenes[at].chapter == book.scenes[next].chapter,
                "Scene is already at the chapter boundary"
            );
            book.scenes.swap(at, next);
            Ok(())
        });
    }

    fn assign_chapter(&mut self, id: String) {
        let chapter = self.chapter_name.trim().to_owned();
        self.manuscript_change(move |book| {
            book.assign_chapter(&id, &chapter)?;
            Ok(())
        });
    }

    fn queue_chapter_move(&mut self, from: String, to: String) {
        if self.metadata_pending {
            return;
        }
        let Some(book) = self.novel.as_ref() else {
            return;
        };
        let before = book.scenes.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let mut preview = book.as_ref().clone();
        if preview.move_chapter(&from, &to).is_err() {
            return;
        }
        let after = preview
            .scenes
            .iter()
            .map(|s| s.id.clone())
            .collect::<Vec<_>>();
        if before == after {
            return;
        }
        self.manuscript_change(move |book| {
            book.move_chapter(&from, &to)?;
            Ok(())
        });
        if self.metadata_pending {
            self.chapter_undo = Some((before, after));
        }
    }

    fn undo_chapter_move(&mut self) {
        let Some((before, after)) = self.chapter_undo.clone() else {
            return;
        };
        self.manuscript_change(move |book| {
            anyhow::ensure!(
                book.scenes.iter().map(|s| &s.id).eq(after.iter()),
                "Scene order changed; chapter move cannot be undone"
            );
            let ranks: BTreeMap<_, _> = before
                .into_iter()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            anyhow::ensure!(
                book.scenes.iter().all(|s| ranks.contains_key(&s.id)),
                "Scene no longer exists"
            );
            book.scenes
                .sort_by_key(|s| ranks.get(&s.id).copied().unwrap_or(usize::MAX));
            Ok(())
        });
    }

    /// The currently opened manuscript and project root, if discovery has
    /// completed. The returned `Arc` is stable until the manifest is replaced.
    pub fn manuscript(&self) -> Option<(PathBuf, Arc<qt_novel::Book>)> {
        Some((self.root.clone()?, self.novel.clone()?))
    }

    /// Open a scene through the normal guarded editor path. Dirty documents
    /// are parked rather than discarded by `load`.
    pub fn open_source(&mut self, path: PathBuf) {
        self.load(path);
    }

    /// Reload manifest metadata after an operation that replaces it (notably
    /// snapshot restore). This never reloads an editor buffer.
    pub fn after_restore(&mut self) {
        self.writer.after_restore();
        self.context = Default::default();
        self.reload_manuscript();
    }

    pub fn reload_manuscript(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if self.metadata_pending {
            self.notice =
                "Manuscript update in progress. Wait for refresh before trying again.".into();
            return;
        }
        self.metadata_pending = true;
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                qt_novel::Book::load(&root).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("manuscript worker stopped: {e}")));
            let _ = tx.send(Event::BookChanged(result)).await;
        });
    }

    // Keep text fields open while the writer selects and edits a name.
    fn form_menu(label: &str) -> egui::containers::menu::MenuButton<'_> {
        use egui::containers::menu::{MenuButton, MenuConfig};
        MenuButton::new(label).config(
            MenuConfig::default().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        )
    }

    fn scene_menu(&mut self, ui: &mut egui::Ui, label: &str) -> bool {
        let mut submitted = false;
        Self::form_menu(label).ui(ui, |ui| {
            if self.novel.is_none() {
                ui.weak("Create a manuscript and its first scene in this project.");
            }
            let title =
                ui.add(egui::TextEdit::singleline(&mut self.scene_title).hint_text("Scene title"));
            let valid = !self.scene_title.trim().is_empty();
            let enter = title.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(valid, egui::Button::new("Create scene"))
                .clicked()
                || (valid && enter)
            {
                self.add_scene();
                submitted = true;
                ui.close();
            }
        });
        submitted
    }

    fn add_scene(&mut self) {
        if self.tool(ActionKind::NewScene).is_none() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let Ok(reservation) = self.writes.clone().try_read_owned() else {
            self.notice = "Version operation in progress. Retry after it finishes.".into();
            return;
        };
        let title = std::mem::take(&mut self.scene_title);
        if title.trim().is_empty() {
            self.notice = "Enter a scene title first.".into();
            return;
        }
        let authorize =
            crate::manuscript::authorize(&self.engine, &self.binding, ActionKind::NewScene);
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _lease = authorize()?;
                let _reservation = reservation;
                qt_novel::with_book_lock(&root, |root| {
                    let mut book = if root.join("novel.json").try_exists()? {
                        qt_novel::Book::load(root)?
                    } else {
                        qt_novel::Book::start_project(root, None)?
                    };
                    book.add_scene(root, title.trim())?;
                    let path = book.scenes.last().expect("new scene").path();
                    Ok((book, path))
                })
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("scene worker stopped: {e}")));
            let _ = tx.send(Event::SceneAdded(result)).await;
        });
    }

    fn link(&mut self, file: PathBuf) {
        if self.tool(ActionKind::LinkScene).is_none() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        if self
            .documents
            .get(&file)
            .is_some_and(|d| d.dirty() || d.saving())
        {
            self.notice = "Save this file before linking it as a scene.".into();
            return;
        }

        let Ok(reservation) = self.writes.clone().try_read_owned() else {
            self.notice = "Version operation in progress. Retry after it finishes.".into();
            return;
        };
        let title = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Opening")
            .to_owned();
        let authorize =
            crate::manuscript::authorize(&self.engine, &self.binding, ActionKind::LinkScene);
        let tx = self.tx.clone();
        self.notice = "Linking scene…".into();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _lease = authorize()?;
                let _reservation = reservation;
                qt_novel::with_book_lock(&root, |root| {
                    if root.join("novel.json").try_exists()? {
                        let mut book = qt_novel::Book::load(root)?;
                        book.link_scene(root, file, &title, "")?;
                        book.save(root)?;
                        Ok(book)
                    } else {
                        qt_novel::Book::start_project(root, Some((file, title, String::new())))
                    }
                })
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(format!("project worker stopped: {e}")));
            let _ = tx.send(Event::ProjectStarted(result)).await;
        });
    }

    fn apply(&mut self, event: Event) {
        if matches!(&event, Event::BookChanged(_)) {
            self.metadata_pending = false;
        }
        match event {
            Event::Opened(event) => match *event {
                Ok(OpenProject {
                    access,
                    root,
                    novel,
                    recovery,
                }) if self.root.as_ref() == Some(&root) => {
                    self.atlas_paths.take();
                    self.documents = Documents::new(access.root());
                    self.access = Some(access);
                    self.replace_book(novel);
                    if self.novel.is_some() && !self.managed_profile {
                        qt_runtime::novel::activate(&self.engine);
                        self.managed_profile = true;
                    }
                    self.notice.clear();
                    if let Some(recovered) = recovery {
                        self.restore_tabs(recovered);
                    }
                    if let Some(path) = self.pending_revisit.take() {
                        self.revisit(&path);
                    }
                    self.list(PathBuf::new());
                }
                Ok(_) => {}
                Err(e) => {
                    self.root = None;
                    self.pending_revisit = None;
                    self.notice = e;
                }
            },
            Event::Listed(path, Ok(entries)) => {
                self.atlas_paths.take();
                self.entries.insert(path, entries);
            }
            Event::Listed(_, Err(e)) => self.notice = e,
            Event::BoundLoaded(request, file, lease, _ack) => {
                let guard = lease.upgrade();
                let result = guard
                    .as_ref()
                    .map(|_| file)
                    .ok_or_else(|| "Source check expired. Open the source again.".to_owned());
                let path = request.path.clone();
                let current = self
                    .pending_load
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &request));
                self.apply(Event::Loaded(request, result));
                // Only the saved snapshot was verified. An external program can
                // still write after the worker read, including during delivery.
                if current
                    && guard.is_some()
                    && self.lookup_error.is_none()
                    && self.selected.as_ref() == Some(&path)
                {
                    self.refresh_if_open(path);
                }
                drop(guard);
            }
            Event::Loaded(request, result) => {
                if !self
                    .pending_load
                    .as_ref()
                    .is_some_and(|pending| Arc::ptr_eq(pending, &request))
                {
                    return;
                }
                self.pending_load = None;
                if let Some(jump) = &request.jump {
                    if !jump.current(self) {
                        self.navigation.message = "Source changed. Repeat the lookup.".into();
                        return;
                    }
                    if let Err(error) = &result {
                        self.navigation.message = error.clone();
                        return;
                    }
                }
                let (file, identity) = match result {
                    Ok(file) => file,
                    Err(error) => {
                        if request.require_clean {
                            self.lookup_error = Some((request.path.clone(), error.clone()));
                            self.notice = error;
                        } else if self.reading.closed.contains(&request.path) {
                            self.lookup_error = Some((
                                request.path.clone(),
                                format!("Could not reopen {}.", request.path.display()),
                            ));
                            self.notice.clear();
                            self.refresh();
                        } else {
                            self.notice = error;
                        }
                        return;
                    }
                };
                if request.path != file.path {
                    return;
                }
                let path = file.path;
                if request.require_clean
                    && self.documents.get(&path).is_some_and(|d| {
                        d.dirty()
                            || d.saving()
                            || d.conflict()
                            || Some(d.disk_revision()) != request.disk_revision
                    })
                {
                    self.notice = "Editor source changed. Refresh the results.".into();
                    self.lookup_error = Some((path.clone(), self.notice.clone()));
                    return;
                }
                self.notice = format!("Opened {}", path.display());
                if let Some(doc) = self.documents.get_mut(&path) {
                    let update = request
                        .disk_revision
                        .map(|revision| doc.observe_disk(revision, file.contents));
                    self.select_document(path.clone());
                    match update {
                        Some(DiskUpdate::Conflict) => {
                            self.notice = "File changed on disk. Kept unsaved edits.".into();
                            return;
                        }
                        Some(DiskUpdate::Obsolete) | None => return,
                        _ => {}
                    }
                } else if request.disk_revision.is_none() {
                    self.show_document(path.clone(), file.contents);
                } else {
                    return;
                }
                if let Some(doc) = self.documents.get_mut(&path) {
                    match identity {
                        Ok(binding) => {
                            let _ = doc.bind(binding, doc.disk_revision());
                        }
                        Err(error) => {
                            self.notice = format!(
                                "Opened {} · Identity unavailable · {error}",
                                path.display()
                            )
                        }
                    }
                }
                if let Some(jump) = &request.jump {
                    self.finish_jump(jump);
                } else if let Some(line) = request.line
                    && let Some(doc) = self.active()
                {
                    let text = doc.text();
                    let start = if line == 1 {
                        Some(0)
                    } else {
                        text.match_indices('\n')
                            .nth(line.saturating_sub(2))
                            .map(|(i, _)| i + 1)
                    };
                    if let Some(start) = start {
                        let first = text[..start].chars().count();
                        let len = text[start..]
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .count();
                        self.restore_atlas_selection([first, first + len]);
                    } else {
                        self.notice = format!("Line {line} is outside the current document.");
                    }
                }
            }
            Event::Saved(request, result) => {
                if result.is_ok() {
                    self.reading.invalidate_progress();
                }
                let Some(doc) = self.documents.get_mut(request.path()) else {
                    return;
                };
                let next = doc.finish_with_revision(
                    &request,
                    result.is_ok(),
                    result.as_ref().ok().cloned(),
                );
                self.notice = match result {
                    Ok(_) => format!("Saved {}", request.path().display()),
                    Err(e) => format!("Save refused: {e}"),
                };
                if let Some(next) = next {
                    self.dispatch_save(next);
                }
            }
            Event::Compare(revision, Ok(file)) => self.recovery.comparison = Some((revision, file)),
            Event::Compare(_, Err(error)) => {
                self.notice = format!("Cannot compare changes · {error}")
            }
            Event::Checked(path, generation, result) => {
                self.checking = self.checking.saturating_sub(1);
                let Some(doc) = self.documents.get_mut(&path) else {
                    return;
                };
                if doc.disk_revision() != generation {
                    return;
                }
                let contents = match result {
                    Ok(contents) => contents,
                    Err(error) => {
                        if self.selected.as_ref() == Some(&path) {
                            self.notice = format!("File check failed: {error}");
                        }
                        return;
                    }
                };
                let already_conflicted = doc.conflict();
                match doc.observe_disk(generation, contents) {
                    DiskUpdate::Conflict if !already_conflicted => {
                        self.notice = format!(
                            "{} changed on disk. Compare changes before saving.",
                            path.display()
                        )
                    }
                    DiskUpdate::Reloaded => {
                        self.notice = format!("Reloaded {} after an external edit.", path.display())
                    }
                    _ => {}
                }
            }
            Event::SceneAdded(Ok((book, path))) => {
                self.replace_book(Some(book));
                self.refresh();
                self.load(path);
                self.notice = "Scene created.".into();
            }
            Event::SceneAdded(Err(e)) => self.notice = format!("Could not create scene: {e}"),
            Event::Draft(Ok(path)) => {
                self.load(path.clone());
                self.refresh();
                self.notice = format!("Created {}", path.display());
            }
            Event::Draft(Err(e)) => self.notice = format!("Could not create draft: {e}"),
            Event::BookChanged(Ok(book)) => {
                self.replace_book(Some(book));
                self.notice = "Manuscript refreshed.".into();
            }
            Event::BookChanged(Err(e)) => self.notice = format!("Could not update manuscript: {e}"),
            Event::ProjectStarted(Ok(book)) => {
                self.replace_book(Some(book));
                qt_runtime::novel::activate(&self.engine);
                self.managed_profile = true;
                self.refresh();
                self.notice = "Added to manuscript.".into();
            }
            Event::ProjectStarted(Err(e)) => self.notice = format!("Could not link scene: {e}"),
        }
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn replace_all(doc: &mut Document, needle: &str, replacement: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let count = doc.text().matches(needle).count();
    if count != 0 {
        let _ = doc.edit(doc.revision(), |text| {
            *text = text.replace(needle, replacement)
        });
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_restore_and_explicit_choice_respect_managed_restrictions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let engine =
            qt_core::Engine::builder(qt_core::config::AgentHome::new(root.join("home")), root)
                .startup_migrations(false)
                .build()
                .unwrap();
        let configured = engine.tools().names();
        assert!(!configured.is_empty());
        let mut files = Files::new(engine.clone(), false);
        files.access = Some(EditorFiles::open(root).unwrap());
        files.restore_assistant(true);
        assert!(engine.tools().is_empty());
        files.restore_assistant(false);
        assert!(engine.tools().is_empty());
        files.select_assistant(false);
        assert_eq!(engine.tools().names(), configured);
        files.select_assistant(true);
        assert!(engine.tools().is_empty());
        assert!(!root.join("novel.json").exists());

        qt_runtime::novel::activate(&engine);
        let mut managed = Files::new(engine.clone(), false);
        managed.access = Some(EditorFiles::open(root).unwrap());
        managed.restore_assistant(false);
        managed.select_assistant(false);
        assert_eq!(engine.tools().names(), ["manuscript"]);
    }

    #[test]
    fn overlapping_saves_preserve_the_last_requested_version_and_newer_edits() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let path = work.join("scene.md");
        std::fs::write(&path, "initial").unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            &work,
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let mut files = Files::new(engine, false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while files.access.is_none() {
            assert!(Instant::now() < deadline, "{}", files.notice);
            files.poll(std::task::Waker::noop());
            std::thread::sleep(Duration::from_millis(5));
        }
        files.show_document("scene.md".into(), "initial".into());
        let edit = |files: &mut Files, text: &str| {
            let doc = files.documents.get_mut(Path::new("scene.md")).unwrap();
            doc.edit(doc.revision(), |s| *s = text.into()).unwrap();
        };
        edit(&mut files, "first");
        let version = files.writes.clone().try_write_owned().unwrap();
        files.save();
        assert!(!files.saving());
        assert!(files.dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "initial");
        drop(version);
        files.save();
        edit(&mut files, "second");
        files.save_all();
        edit(&mut files, "still typing");
        while files.saving() {
            assert!(Instant::now() < deadline, "{}", files.notice);
            files.poll(std::task::Waker::noop());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), "second");
        let doc = files.active().unwrap();
        assert_eq!(doc.text(), "still typing");
        assert!(doc.dirty());
    }

    #[test]
    fn atlas_reuses_large_listings_and_tracks_open_only_documents() {
        let dir = tempfile::tempdir().unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            dir.path(),
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let mut files = Files::new(engine, false);
        let entries = (0..10_000)
            .map(|i| {
                let name = format!("{i:05}.md");
                EditorDirEntry {
                    path: PathBuf::from(&name),
                    name,
                    is_dir: false,
                }
            })
            .collect();
        files.apply(Event::Listed(PathBuf::new(), Ok(entries)));
        files.show_document("00000.md".into(), String::new());
        files.show_document("draft/extra.md".into(), String::new());
        let paths = files.atlas_paths();
        assert_eq!(paths.len(), 10_001);
        for _ in 0..100 {
            assert!(std::ptr::eq(paths, files.atlas_paths()));
            assert_eq!(files.atlas_paths()[9999], Path::new("09999.md"));
        }
        files.close_active();
        assert_eq!(files.atlas_paths().len(), 10_000);
        files.apply(Event::Listed(PathBuf::new(), Ok(Vec::new())));
        assert_eq!(files.atlas_paths(), &[PathBuf::from("00000.md")]);
        files.close_active();
        assert!(files.atlas_paths().is_empty());
    }

    #[test]
    fn repeated_opens_refresh_clean_buffers_and_ignore_superseded_reads() {
        let dir = tempfile::tempdir().unwrap();
        let engine = qt_core::Engine::builder(
            qt_core::config::AgentHome::new(dir.path().join("home")),
            dir.path(),
        )
        .startup_migrations(false)
        .build()
        .unwrap();
        let mut files = Files::new(engine, false);
        let path = PathBuf::from("scene.md");
        files.show_document(path.clone(), "original".into());
        let request = |files: &Files| {
            Arc::new(Load {
                line: None,
                jump: None,
                require_clean: false,
                path: path.clone(),
                disk_revision: Some(files.active().unwrap().disk_revision()),
            })
        };
        let reply = |req, text: &str| {
            Event::Loaded(
                req,
                Ok((
                    EditorFile {
                        path: path.clone(),
                        contents: text.into(),
                    },
                    Err("test".into()),
                )),
            )
        };
        let expired = request(&files);
        files.pending_load = Some(expired.clone());
        let (ack, _) = tokio::sync::oneshot::channel();
        let lease: Arc<SourceLease> = Arc::new(());
        let Event::Loaded(_, Ok(file)) = reply(expired.clone(), "expired") else {
            unreachable!()
        };
        let queued = Event::BoundLoaded(expired, file, Arc::downgrade(&lease), ack);
        drop(lease);
        files.apply(queued);
        assert_eq!(files.active().unwrap().text(), "original");
        assert!(files.notice.contains("expired"));
        let older = request(&files);
        let newer = request(&files);
        files.pending_load = Some(newer.clone());
        files.apply(reply(older, "old"));
        assert_eq!(files.active().unwrap().text(), "original");
        files.apply(reply(newer, "fresh"));
        assert_eq!(files.active().unwrap().text(), "fresh");
        assert!(!files.dirty());
        let during_edit = request(&files);
        files.pending_load = Some(during_edit.clone());
        let doc = files.documents.get_mut(&path).unwrap();
        doc.edit(doc.revision(), |s| s.push('!')).unwrap();
        files.apply(reply(during_edit, "newer"));
        assert_eq!(files.active().unwrap().text(), "fresh!");
        assert!(files.active().unwrap().conflict());
    }

    #[test]
    fn accessible_caret_survives_focus_requested_after_layout() {
        use egui::text::{CCursor, CCursorRange};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let id = egui::Id::new("first focus");
        let mut draft = format!("{}\nCafé 🌊\n", "a".repeat(520));
        let end = draft.chars().count();
        let mut frame = || {
            let out = ctx.run_ui(Default::default(), |ui| {
                let field = document_field(
                    ui,
                    id,
                    &mut draft,
                    |ui, text, width| logical::plain(ui, text, width, true),
                    |field| field,
                );
                field.response.response.request_focus();
            });
            let tree = out.platform_output.accesskit_update.as_ref().unwrap();
            let node = |id| &tree.nodes.iter().find(|(key, _)| *key == id).unwrap().1;
            let editor = node(id.accesskit_id());
            let selection = editor.text_selection().unwrap();
            let offset = |pos: egui::accesskit::TextPosition| {
                assert!(editor.children().contains(&pos.node));
                assert!(pos.character_index <= node(pos.node).character_lengths().len());
                editor
                    .children()
                    .iter()
                    .take_while(|&&key| key != pos.node)
                    .map(|&key| node(key).character_lengths().len())
                    .sum::<usize>()
                    + pos.character_index
            };
            let result = (
                [offset(selection.anchor), offset(selection.focus)],
                selection.focus,
            );
            out.drop_without_applying_deltas();
            result
        };
        let first = frame();
        assert_eq!(first.0, [end, end]);
        assert_eq!(first.1.character_index, 0);
        assert_eq!(frame(), first, "focus must not move the accessible caret");
        let mut state = egui::TextEdit::load_state(&ctx, id).unwrap();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(end - 1),
            CCursor::new(253),
        )));
        state.store(&ctx, id);
        assert_eq!(frame().0, [end - 1, 253]);
    }

    #[test]
    fn ime_candidate_stays_in_the_visible_editor_near_edges() {
        use egui::{Rect, pos2, vec2};
        let bounds = Rect::from_min_max(pos2(103., 200.), pos2(343., 380.));
        for (x, y) in [(103., 200.), (341., 205.), (336., 360.)] {
            let cursor = Rect::from_min_size(pos2(x, y), vec2(1., 18.));
            let rect = preedit_panel(cursor, bounds, vec2(99., 25.));
            assert!(bounds.contains_rect(rect));
            assert!(!rect.intersects(cursor));
            assert_eq!(rect.top() > cursor.bottom(), y < 300.);
        }
    }

    #[test]
    fn ime_preedit_is_transient_and_commit_updates_the_document_once() {
        use egui::{Event, ImeEvent, RawInput};
        let ctx = egui::Context::default();
        let mut docs = Documents::new(Path::new("novel"));
        let doc = docs.open(EditorFile {
            path: "chapter.md".into(),
            contents: String::new(),
        });
        let frame = |doc: &mut Document, events| {
            ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut buffer = EditorBuffer::new(doc);
                    let response = document_field(
                        ui,
                        egui::Id::new("ime"),
                        &mut buffer,
                        |ui, text, width| logical::plain(ui, text, width, true),
                        |field| field,
                    );
                    response.response.response.request_focus();
                },
            )
            .drop_without_applying_deltas();
        };
        frame(doc, vec![]);
        frame(
            doc,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "ni".into(),
                active_range_chars: None,
            })],
        );
        assert!(!doc.dirty());
        frame(doc, vec![Event::Ime(ImeEvent::Commit("你".into()))]);
        assert_eq!(doc.text(), "你");
        assert!(doc.dirty());
    }

    #[test]
    fn replacement_is_explicit_and_marks_the_buffer_dirty() {
        let mut docs = Documents::new(Path::new("work"));
        let doc = docs.open(EditorFile {
            path: "scene.md".into(),
            contents: "one one".into(),
        });
        assert_eq!(replace_all(doc, "one", "two"), 2);
        assert_eq!(doc.text(), "two two");
        assert!(doc.dirty());
        assert_eq!(replace_all(doc, "", "ignored"), 0);
    }

    #[test]
    fn only_markdown_can_be_linked_as_a_first_scene() {
        assert!(is_markdown(Path::new("draft.MD")));
        assert!(is_markdown(Path::new("draft.markdown")));
        assert!(!is_markdown(Path::new("novel.json")));
    }
}
