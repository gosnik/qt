//! Dockable manuscript management.  Prose remains owned by [`crate::files::Files`];
//! this panel only manages the portable `novel.json` and long-running book jobs.

mod bible;
mod branches;
mod editions;
mod preview;
mod publishing;
mod sugarcube;

use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

use async_channel::{Receiver, Sender};

use crate::files::Files;
use qt_runtime::qt_extensions::workbench::{Manager, UiBinding, UiLease};

/// Capture only immutable identity on the UI thread. Check the live registry
/// on the worker and keep its leases until the operation has completed.
pub(crate) fn authorize(
    engine: &qt_core::Engine,
    binding: &Option<UiBinding>,
    kind: ActionKind,
) -> impl FnOnce() -> Result<UiLease, String> + use<> {
    let manager = Manager::new(engine.home());
    let root = engine.cwd().to_owned();
    let binding = binding.clone();
    move || {
        let binding = binding.ok_or("Writing tools unavailable. Reload project packages.")?;
        manager
            .lease_ui(&root, &binding, kind)
            .map_err(|e| format!("Reload project packages · {e:#}"))
    }
}
use qt_runtime::qt_extensions::workbench::script::{ActionKind, UiAction};

/// Only run against the saved manuscript visible when the author clicked.
/// Keep the UI responsive while serializing these jobs with restore and save.
fn editorial_job<T: Send + 'static>(
    engine: &qt_core::Engine,
    binding: &Option<UiBinding>,
    kind: ActionKind,
    files: &Files,
    book: &qt_novel::Book,
    work: impl FnOnce(&std::path::Path, &qt_novel::Book) -> anyhow::Result<T> + Send + 'static,
) -> Result<Receiver<anyhow::Result<T>>, String> {
    let reservation = files
        .reserve_version()
        .ok_or("Save open edits and wait for pending changes first.")?;
    let check = authorize(engine, binding, kind);
    let expected = book.clone();
    let root = engine.cwd().to_owned();
    let (tx, rx) = async_channel::bounded(1);
    engine.spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _lease = check().map_err(anyhow::Error::msg)?;
            let _reservation = reservation;
            qt_novel::with_book_lock(&root, |root| {
                anyhow::ensure!(
                    qt_novel::Book::pending_restore(root)?.is_none(),
                    "Finish restoring the manuscript first."
                );
                anyhow::ensure!(
                    qt_novel::Book::load(root)? == expected,
                    "Manuscript changed. Reload the manuscript first."
                );
                work(root, &expected)
            })
        })
        .await
        .unwrap_or_else(|e| Err(e.into()));
        let _ = tx.send(result).await;
    });
    Ok(rx)
}

struct History {
    snapshots: Vec<qt_novel::Snapshot>,
    recovery: Option<String>,
}

enum Restore {
    Recovery(String),
    Reviewed(qt_novel::RestorePreview),
}

enum VersionView {
    Confirm(qt_novel::RestorePreview),
    Compare(String, String),
    Open(PathBuf),
}

enum Event {
    Notice(PathBuf, ActionKind, Result<String, String>),
    Snapshots(PathBuf, Result<History, String>),
    Alternates(PathBuf, Result<Vec<qt_novel::Alternate>, String>),
    Restored(PathBuf, Result<(), String>),
    Report(PathBuf, u64, Result<String, String>),
}

/// The manuscript dock. It deliberately has no copy of `Book`: `Files` is
/// the source of truth for the open project and protects unsaved prose.
pub struct Manuscript {
    engine: qt_core::Engine,
    binding: Option<UiBinding>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    selected_scene: Option<String>,
    notice: String,
    book_marker: Option<Weak<qt_novel::Book>>,
    title: String,
    author: String,
    target: String,
    daily_target: String,
    front_matter: String,
    headings: bool,
    scene_title: String,
    scene_chapter: String,
    scene_pov: String,
    scene_day: String,
    scene_location: String,
    scene_status: String,
    scene_summary: String,
    editor_scene: Option<String>,
    baseline: Option<qt_novel::Scene>,
    snapshot_label: String,
    alternate_label: String,
    snapshots: Vec<qt_novel::Snapshot>,
    alternates: Vec<qt_novel::Alternate>,
    history_root: Option<PathBuf>,
    version_work: Option<Receiver<anyhow::Result<VersionView>>>,
    comparison: Option<(String, String)>,
    pub(crate) open_alternate: Option<PathBuf>,
    recovery: Option<String>,
    restore_pending: Option<qt_novel::RestorePreview>,
    reveal_confirmation: bool,
    branches: branches::Branches,
    preview: preview::Preview,
    publishing: publishing::Publishing,
    sugarcube: sugarcube::Panel,
    bible: bible::Panel,
    editions: editions::Editions,
    report_generation: u64,
    report_kind: String,
    report_query: String,
    report: String,
}

impl Manuscript {
    pub(crate) fn twine_location(&self) -> String {
        self.sugarcube.location()
    }
    pub(crate) fn twine_title(&self) -> String {
        self.sugarcube.title()
    }

    pub(crate) fn twine_workspace(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        conversation: &qt_core::Conversation,
    ) {
        self.binding.clone_from(&files.binding);
        egui::ScrollArea::vertical()
            .id_salt("twine-workspace")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.sugarcube
                    .ui(ui, &self.engine, &self.binding, files, conversation);
            });
    }

    fn open_story(&self, ui: &mut egui::Ui, files: &mut Files) {
        if ui
            .button("Twine · SugarCube & Harlowe")
            .on_hover_text("Open the story workspace in the editor")
            .clicked()
        {
            files.request_twine = true;
        }
    }
    pub(crate) fn shutdown_player(&mut self) {
        self.sugarcube.shutdown();
    }
    pub(crate) fn begin_frame(&mut self) {
        self.sugarcube.visible = false;
    }
    pub(crate) fn finish_frame(&mut self) {
        if !self.sugarcube.visible {
            self.sugarcube.hide();
        }
    }

    pub fn new(engine: qt_core::Engine) -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            engine,
            binding: None,
            tx,
            rx,
            selected_scene: None,
            notice: String::new(),
            book_marker: None,
            title: String::new(),
            author: String::new(),
            target: String::new(),
            daily_target: String::new(),
            front_matter: String::new(),
            headings: true,
            scene_title: String::new(),
            scene_chapter: String::new(),
            scene_pov: String::new(),
            scene_day: String::new(),
            scene_location: String::new(),
            scene_status: String::new(),
            scene_summary: String::new(),
            editor_scene: None,
            baseline: None,
            snapshot_label: String::new(),
            alternate_label: String::new(),
            snapshots: Vec::new(),
            alternates: Vec::new(),
            history_root: None,
            version_work: None,
            comparison: None,
            open_alternate: None,
            recovery: None,
            restore_pending: None,
            reveal_confirmation: false,
            branches: Default::default(),
            preview: Default::default(),
            publishing: Default::default(),
            sugarcube: Default::default(),
            bible: Default::default(),
            editions: Default::default(),
            report_generation: 0,
            report_kind: "timeline".into(),
            report_query: String::new(),
            report: String::new(),
        }
    }

    /// Renders its own scroll area so it is safe in both a dock leaf and a
    /// narrow side panel.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &mut Files,
        actions: &[UiAction],
        conversation: &qt_core::Conversation,
    ) {
        self.binding.clone_from(&files.binding);
        self.poll(files);
        if let Some(work) = &self.version_work {
            match work.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(40));
                }
                result => {
                    self.version_work = None;
                    match result {
                        Ok(Ok(VersionView::Compare(label, lines))) => {
                            self.comparison = Some((label, lines))
                        }
                        Ok(Ok(VersionView::Confirm(preview))) => {
                            self.restore_pending = Some(preview);
                            self.reveal_confirmation = true;
                        }
                        Ok(Ok(VersionView::Open(path))) => self.open_alternate = Some(path),
                        Ok(Err(error)) => self.notice = format!("Version unavailable · {error:#}"),
                        Err(_) => self.notice = "Version worker stopped.".into(),
                    }
                }
            }
        }
        let Some((root, book)) = files.manuscript() else {
            egui::ScrollArea::vertical()
                .id_salt("plain-manuscript")
                .show(ui, |ui| {
                    ui.add_space(6.);
                    ui.weak("MANUSCRIPT");
                    ui.label(
                        "Link a draft to organize chapters and scenes. The file stays in place.",
                    );
                    files.scene_action(ui);
                    ui.add_space(10.);
                    ui.separator();
                    ui.weak("WRITING TOOLS");
                    files.outline_button(ui);
                    files.story_button(ui);
                    ui.collapsing("Writing assistance", |ui| {
                        files.writer_button(ui, "Writer Style")
                    });
                    if actions.iter().any(|a| a.kind == ActionKind::Editions) {
                        ui.collapsing("Read edition", |ui| {
                            self.editions
                                .ui(ui, &self.engine, &self.binding, files, None)
                        });
                    }
                    if actions.iter().any(|a| a.kind == ActionKind::Publishing) {
                        self.open_story(ui, files);
                    }
                });
            return;
        };
        self.sync_book(&book);
        let current = files.selected_scene();
        let id = current.as_ref().map(|scene| scene.id.clone());
        if self.editor_scene != id {
            self.editor_scene = id.clone();
            self.selected_scene = id;
            if let Some(scene) = current {
                self.load_scene_form(&scene);
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("manuscript-dock")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.contents(ui, files, &root, &book, actions, conversation)
            });
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        files: &mut Files,
        root: &std::path::Path,
        book: &qt_novel::Book,
        actions: &[UiAction],
        conversation: &qt_core::Conversation,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(&book.title);
            ui.small(format!(
                "{} {}",
                book.scenes.len(),
                if book.scenes.len() == 1 {
                    "scene"
                } else {
                    "scenes"
                }
            ));
            if ui.small_button("Reload").clicked() {
                if files.dirty() {
                    self.notice = "Save or resolve open edits before reloading metadata.".into();
                } else {
                    files.reload_manuscript();
                }
            }
        });
        if !self.notice.is_empty() {
            ui.small(&self.notice);
        }

        if actions.iter().any(|a| a.kind == ActionKind::Publishing) {
            self.open_story(ui, files);
        }
        for action in actions {
            ui.push_id(&action.id, |ui| match action.kind {
                ActionKind::LinkScene | ActionKind::NewScene => {}
                ActionKind::Chapters => {
                    if let Some(scene) = self
                        .selected_scene
                        .as_deref()
                        .and_then(|id| book.scenes.iter().find(|s| s.id == id))
                    {
                        ui.strong(&scene.title);
                        ui.horizontal_wrapped(|ui| {
                            if !scene.chapter.is_empty() {
                                ui.label(&scene.chapter);
                                ui.separator();
                            }
                            ui.weak(&scene.status);
                            if !scene.pov.is_empty() {
                                ui.separator();
                                ui.label(&scene.pov);
                            }
                        });
                        ui.collapsing("Scene details", |ui| self.scene_details(ui, files, book));
                    } else {
                        ui.weak("Open a scene to inspect it.");
                    }
                    ui.collapsing("Find or reorder scenes", |ui| {
                        self.scene_list(ui, files, book)
                    });
                    ui.separator();
                    ui.collapsing("Book settings", |ui| self.book_settings(ui, files));
                }
                ActionKind::DraftPreview => files.preview_button(ui),
                ActionKind::Outline => files.outline_button(ui),
                ActionKind::StoryContext => files.story_button(ui),
                ActionKind::WriterStyle => {}
                kind => {
                    ui.collapsing(&action.title, |ui| {
                        if kind == ActionKind::Versions && self.version_work.is_some() {
                            // Keep the list in place while reading the selected version.
                            ui.disable();
                        } else if matches!(kind, ActionKind::Versions | ActionKind::Publish)
                            && !files.version_ready()
                        {
                            ui.label("Save all edits and wait for pending work to finish.");
                            return;
                        }
                        match kind {
                            ActionKind::Branches => self.branches.ui(
                                ui,
                                &self.engine,
                                &self.binding,
                                files,
                                book,
                                self.selected_scene.as_deref(),
                            ),
                            ActionKind::Preview => self.preview.ui(
                                ui,
                                &self.engine,
                                &self.binding,
                                files,
                                conversation,
                            ),
                            ActionKind::Publishing => {
                                self.publishing
                                    .ui(ui, &self.engine, &self.binding, files, book)
                            }
                            ActionKind::StoryBible => self.bible.ui(
                                ui,
                                &self.engine,
                                &self.binding,
                                files,
                                book,
                                self.selected_scene.as_deref(),
                            ),
                            ActionKind::Editions => {
                                self.editions
                                    .ui(ui, &self.engine, &self.binding, files, Some(book))
                            }
                            ActionKind::Versions => self.versions(ui, files, root, book),
                            ActionKind::Publish => self.publish(ui, root, book),
                            ActionKind::Research => self.research(ui, root, book, files),
                            _ => {}
                        }
                    });
                }
            });
        }
        if actions
            .iter()
            .any(|a| matches!(a.kind, ActionKind::Research | ActionKind::WriterStyle))
        {
            ui.collapsing("Writing assistance", |ui| {
                files.writer_button(ui, "Writer Style");
                if !actions.iter().any(|a| a.kind == ActionKind::Research) {
                    return;
                }
                ui.label("The Assistant has read-only access to this manuscript.");
                if ui.button("Install writing prompts").clicked() {
                    self.install_prompts(root.to_path_buf());
                }
            });
        }
    }

    fn sync_book(&mut self, book: &Arc<qt_novel::Book>) {
        if self.book_marker.as_ref().is_some_and(|marker| {
            marker
                .upgrade()
                .is_some_and(|previous| Arc::ptr_eq(&previous, book))
        }) {
            return;
        }
        // Follow metadata from the outline when there is no uncommitted
        // inspector edit. Never overwrite a dirty form on an external reload.
        if let Some(before) = self.baseline.as_ref()
            && let Some(now) = book.scenes.iter().find(|s| s.id == before.id)
            && (self.matches_form(before) || self.matches_form(now))
        {
            self.load_scene_form(now);
        }
        self.book_marker = Some(Arc::downgrade(book));
        self.title.clone_from(&book.title);
        self.author.clone_from(&book.author);
        self.target = book.target.to_string();
        self.daily_target = book.daily_target.to_string();
        self.front_matter.clone_from(&book.front_matter);
        self.headings = book.headings;
        if self
            .selected_scene
            .as_ref()
            .is_some_and(|id| !book.scenes.iter().any(|scene| &scene.id == id))
        {
            self.selected_scene = None;
        }
    }

    fn book_settings(&mut self, ui: &mut egui::Ui, files: &mut Files) {
        ui.label("Title");
        ui.text_edit_singleline(&mut self.title);
        ui.label("Author");
        ui.text_edit_singleline(&mut self.author);
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.target).hint_text("Book target"));
            ui.add(egui::TextEdit::singleline(&mut self.daily_target).hint_text("Daily target"));
        });
        ui.checkbox(
            &mut self.headings,
            "Emit chapter and scene headings when publishing",
        );
        ui.label("Front matter");
        ui.add(egui::TextEdit::multiline(&mut self.front_matter).desired_rows(3));
        if ui.button("Save book settings").clicked() {
            let title = self.title.trim().to_owned();
            let author = self.author.trim().to_owned();
            let front_matter = self.front_matter.clone();
            let headings = self.headings;
            let target = self.target.trim().parse::<usize>();
            let daily_target = self.daily_target.trim().parse::<usize>();
            match (target, daily_target) {
                (Ok(target), Ok(daily_target)) if !title.is_empty() => {
                    files.manuscript_change(move |book| {
                        book.title = title;
                        book.author = author;
                        book.target = target;
                        book.daily_target = daily_target;
                        book.front_matter = front_matter;
                        book.headings = headings;
                        Ok(())
                    })
                }
                _ => self.notice = "Title and numeric targets are required.".into(),
            }
        }
    }

    fn scene_list(&mut self, ui: &mut egui::Ui, files: &mut Files, book: &qt_novel::Book) {
        ui.strong("Scenes");
        ui.small("Focus a scene, then Alt+↑ or Alt+↓ to reorder it.");
        let height = crate::views::scene_row_height(ui);
        let row_scope = ui.make_persistent_id("manuscript-scene-focus");
        egui::ScrollArea::vertical()
            .id_salt("manuscript-scenes")
            .max_height(320.)
            .show_rows(ui, height, book.scenes.len(), |ui, rows| {
                for index in rows {
                    let scene = &book.scenes[index];
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), height),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let down = ui
                                .add_enabled(
                                    index + 1 < book.scenes.len(),
                                    egui::Button::new("↓").small(),
                                )
                                .on_hover_text("Move down (Alt+↓ when the scene is focused)")
                                .clicked();
                            let up = ui
                                .add_enabled(index > 0, egui::Button::new("↑").small())
                                .on_hover_text("Move up (Alt+↑ when the scene is focused)")
                                .clicked();
                            let open = ui.small_button("Open").clicked();
                            let selected = self.selected_scene.as_deref() == Some(&scene.id);
                            let label = if scene.chapter.is_empty() {
                                scene.title.clone()
                            } else {
                                format!("{} · {}", scene.chapter, scene.title)
                            };
                            let title = ui
                                .scope_builder(
                                    egui::UiBuilder::new().id(row_scope.with(&scene.id)),
                                    |ui| {
                                        ui.add_sized(
                                            [ui.available_width().max(18.), height],
                                            egui::Button::selectable(selected, &label).truncate(),
                                        )
                                    },
                                )
                                .inner
                                .on_hover_text(format!(
                                    "{label}. Alt+↑/Alt+↓ reorders a focused scene."
                                ));
                            if title.clicked() {
                                title.request_focus();
                                self.selected_scene = Some(scene.id.clone());
                                self.load_scene_form(scene);
                            }
                            if open {
                                files.open_source(scene.path());
                            }
                            let keyboard_up = title.has_focus()
                                && ui.input_mut(|input| {
                                    input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp)
                                });
                            let keyboard_down = title.has_focus()
                                && ui.input_mut(|input| {
                                    input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)
                                });
                            if up || down || keyboard_up || keyboard_down {
                                files.move_scene(scene.id.clone(), up || keyboard_up);
                            }
                        },
                    );
                }
            });
    }

    fn matches_form(&self, scene: &qt_novel::Scene) -> bool {
        self.scene_title == scene.title
            && self.scene_chapter == scene.chapter
            && self.scene_pov == scene.pov
            && self.scene_day.parse() == Ok(scene.day)
            && self.scene_location == scene.location
            && self.scene_status == scene.status
            && self.scene_summary == scene.summary
    }

    fn load_scene_form(&mut self, scene: &qt_novel::Scene) {
        self.baseline = Some(scene.clone());
        self.scene_title.clone_from(&scene.title);
        self.scene_chapter.clone_from(&scene.chapter);
        self.scene_pov.clone_from(&scene.pov);
        self.scene_day = scene.day.to_string();
        self.scene_location.clone_from(&scene.location);
        self.scene_status.clone_from(&scene.status);
        self.scene_summary.clone_from(&scene.summary);
    }

    fn scene_details(&mut self, ui: &mut egui::Ui, files: &mut Files, book: &qt_novel::Book) {
        let Some(id) = self.selected_scene.clone() else {
            ui.small("Select a scene to edit its metadata.");
            return;
        };
        let Some(current) = book.scenes.iter().find(|scene| scene.id == id) else {
            return;
        };
        if self.baseline.as_ref() != Some(current) {
            ui.weak("Scene details changed.");
            if ui.button("Reload details").clicked() {
                self.load_scene_form(current);
            }
            return;
        }
        for (label, field) in [
            ("Title", &mut self.scene_title),
            ("Chapter", &mut self.scene_chapter),
            ("Point of view", &mut self.scene_pov),
            ("Day", &mut self.scene_day),
            ("Location", &mut self.scene_location),
            ("Status", &mut self.scene_status),
        ] {
            ui.weak(label);
            ui.add(egui::TextEdit::singleline(field).desired_width(f32::INFINITY));
        }
        ui.weak("Summary");
        ui.add(
            egui::TextEdit::multiline(&mut self.scene_summary)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if ui.button("Save scene details").clicked() {
            let day = match self.scene_day.trim().parse() {
                Ok(day) => day,
                Err(_) => {
                    self.notice = "Day must be a number.".into();
                    return;
                }
            };
            let (title, chapter, pov, location, status, summary) = (
                self.scene_title.trim().to_owned(),
                self.scene_chapter.trim().to_owned(),
                self.scene_pov.trim().to_owned(),
                self.scene_location.trim().to_owned(),
                self.scene_status.trim().to_owned(),
                self.scene_summary.clone(),
            );
            files.manuscript_change(move |book| {
                let scene = book
                    .scenes
                    .iter_mut()
                    .find(|scene| scene.id == id)
                    .ok_or_else(|| anyhow::anyhow!("Scene no longer exists"))?;
                scene.title = title;
                scene.chapter = chapter;
                scene.pov = pov;
                scene.day = day;
                scene.location = location;
                scene.status = status;
                scene.summary = summary;
                Ok(())
            });
        }
    }

    fn versions(
        &mut self,
        ui: &mut egui::Ui,
        files: &mut Files,
        root: &std::path::Path,
        book: &qt_novel::Book,
    ) {
        if self.history_root.as_deref() != Some(root) {
            self.history_root = Some(root.to_owned());
            self.snapshots.clear();
            self.alternates.clear();
            self.restore_pending = None;
            self.recovery = None;
            self.list_versions(root.to_owned());
        }
        if let Some(id) = self.recovery.clone() {
            ui.colored_label(egui::Color32::YELLOW, "Interrupted restore");
            ui.label(format!("Recover manuscript, Story Memory and Writer Style from {id}? QT saves a copy of surviving files first."));
            if files.dirty() {
                ui.label("Resolve open edits before recovery.");
            }
            if ui
                .add_enabled(
                    !files.dirty(),
                    egui::Button::new("Recover interrupted restore"),
                )
                .clicked()
            {
                self.restore(files, root.to_owned(), Restore::Recovery(id));
            }
            if ui.button("Refresh versions").clicked() {
                self.list_versions(root.to_owned());
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.snapshot_label).hint_text("Version name"));
            if ui.button("Save version").clicked() {
                self.snapshot(files, root.to_path_buf(), false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.alternate_label)
                    .hint_text("Alternate draft name"),
            );
            if ui.button("Alternate").clicked() {
                self.snapshot(files, root.to_path_buf(), true);
            }
        });
        if ui.button("Refresh versions").clicked() {
            self.list_versions(root.to_path_buf());
        }
        if let Some((label, lines)) = &self.comparison {
            ui.strong(format!("{label} → saved manuscript"));
            ui.weak("Comparison at the time you clicked Compare. Unsaved edits are excluded.");
            let close = ui.small_button("Close comparison").clicked();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(lines).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
            if close {
                self.comparison = None;
            }
        }
        let mut confirmed = None;
        for snapshot in &self.snapshots {
            ui.push_id(&snapshot.id, |ui| {
                ui.label(&snapshot.label);
                ui.weak(&snapshot.created_at);
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Compare").clicked() {
                        let id = snapshot.id.clone();
                        let label = snapshot.label.clone();
                        self.comparison = None;
                        self.restore_pending = None;
                        match editorial_job(
                            &self.engine,
                            &self.binding,
                            ActionKind::Versions,
                            files,
                            book,
                            move |root, _| {
                                Ok(VersionView::Compare(
                                    label,
                                    qt_novel::comparison_report(root, &id)?,
                                ))
                            },
                        ) {
                            Ok(rx) => self.version_work = Some(rx),
                            Err(e) => self.notice = e,
                        }
                    }
                    if ui.small_button("Restore…").clicked() {
                        self.comparison = None;
                        self.restore_pending = None;
                        let expected = snapshot.clone();
                        match editorial_job(
                            &self.engine,
                            &self.binding,
                            ActionKind::Versions,
                            files,
                            book,
                            move |root, _| qt_novel::Book::preview_restore(root, &expected)
                                .map(VersionView::Confirm),
                        ) {
                            Ok(rx) => self.version_work = Some(rx),
                            Err(error) => self.notice = error,
                        }
                    }
                });
                if self.restore_pending.as_ref().is_some_and(|preview| preview.snapshot() == snapshot) {
                    let confirmation = ui.vertical(|ui| {
                        ui.strong(format!("Restore “{}”?", snapshot.label));
                        ui.label("QT saves a recovery version before replacing your manuscript and story notes.");
                        if let Some(preview) = &self.restore_pending {
                            let (live, saved) = preview.writer_style_revisions();
                            let change = match (live, saved) {
                                (Some(from), Some(to)) => Some(format!("Writer Style · replace revision {from} with saved revision {to}.")),
                                (Some(from), None) => Some(format!("This version has no Writer Style. Revision {from} will remain in the recovery copy only.")),
                                (None, Some(to)) => Some(format!("Writer Style · restore revision {to}.")),
                                (None, None) => None,
                            };
                            if let Some(detail) = change {
                                ui.label(detail);
                            }
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Confirm restore").clicked() {
                                if files.dirty() {
                                    self.notice = "Save or resolve all editor changes before restoring.".into();
                                } else {
                                    confirmed = self.restore_pending.take();
                                }
                            }
                            if ui.button("Cancel").clicked() {
                                self.restore_pending = None;
                            }
                        });
                    });
                    if std::mem::take(&mut self.reveal_confirmation) {
                        confirmation.response.scroll_to_me(None);
                    }
                }
            });
        }
        if let Some(preview) = confirmed {
            self.restore(files, root.to_path_buf(), Restore::Reviewed(preview));
            return;
        }
        for alternate in &self.alternates {
            ui.push_id(&alternate.id, |ui| {
                ui.label(&alternate.title);
                ui.weak(&alternate.created_at);
                if ui
                    .small_button("Open alternate")
                    .on_hover_text("Edit this draft as a separate project")
                    .clicked()
                {
                    let expected = alternate.clone();
                    self.restore_pending = None;
                    match editorial_job(
                        &self.engine,
                        &self.binding,
                        ActionKind::Versions,
                        files,
                        book,
                        move |root, _| {
                            qt_novel::Book::load_alternate(root, &expected.id)?;
                            anyhow::ensure!(
                                qt_novel::Book::list_alternates(root)?.contains(&expected),
                                "Alternate changed. Refresh versions."
                            );
                            let path = root.join(".qt/alternates").join(expected.id);
                            Ok(VersionView::Open(path))
                        },
                    ) {
                        Ok(rx) => self.version_work = Some(rx),
                        Err(e) => self.notice = e,
                    }
                }
            });
        }
    }

    fn publish(&mut self, ui: &mut egui::Ui, root: &std::path::Path, book: &qt_novel::Book) {
        ui.horizontal_wrapped(|ui| {
            for format in ["md", "docx", "epub", "pdf"] {
                if ui.button(format.to_uppercase()).clicked() {
                    self.publish_book(root.to_path_buf(), book.clone(), format);
                }
            }
        });
    }

    fn research(
        &mut self,
        ui: &mut egui::Ui,
        root: &std::path::Path,
        book: &qt_novel::Book,
        files: &Files,
    ) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("manuscript-report")
                .selected_text(&self.report_kind)
                .show_ui(ui, |ui| {
                    for kind in [
                        "search",
                        "outline",
                        "profile",
                        "character",
                        "timeline",
                        "continuity",
                        "bible",
                        "threads",
                        "arcs",
                        "pacing",
                    ] {
                        if ui
                            .selectable_value(&mut self.report_kind, kind.into(), kind)
                            .changed()
                        {
                            self.report.clear();
                            self.report_generation += 1;
                        }
                    }
                });
            if matches!(
                self.report_kind.as_str(),
                "profile" | "character" | "search" | "bible"
            ) {
                let hint = if matches!(self.report_kind.as_str(), "profile" | "character") {
                    "Name or @character ID"
                } else {
                    "Search terms"
                };
                if ui
                    .add(egui::TextEdit::singleline(&mut self.report_query).hint_text(hint))
                    .changed()
                {
                    self.report.clear();
                    self.report_generation += 1;
                }
            }
            if ui.button("Run report").clicked() {
                if files.dirty() {
                    self.notice =
                        "Save edits before analysis so results match the manuscript.".into();
                } else {
                    self.report(
                        root.to_path_buf(),
                        book.clone(),
                        self.report_kind.clone(),
                        self.report_query.clone(),
                    );
                }
            }
        });
        // Retain the report area while choosing a new report to keep the
        // controls under the pointer in a scrolled, narrow inspector.
        ui.add(
            egui::TextEdit::multiline(&mut self.report)
                .desired_rows(14)
                .hint_text("Run a report to see its results here.")
                .interactive(false),
        );
    }

    fn poll(&mut self, files: &mut Files) {
        while let Ok(event) = self.rx.try_recv() {
            let root = match &event {
                Event::Notice(root, _, _)
                | Event::Snapshots(root, _)
                | Event::Alternates(root, _)
                | Event::Restored(root, _)
                | Event::Report(root, _, _) => root,
            };
            if root != self.engine.cwd() {
                continue;
            }
            match event {
                Event::Notice(root, kind, Ok(message)) => {
                    files.manuscript_notice(&message);
                    self.notice = message;
                    if kind == ActionKind::Versions && files.has_versions() {
                        self.list_versions(root);
                    }
                }
                Event::Notice(_, _, Err(error)) => {
                    self.notice = format!("Manuscript operation failed: {error}")
                }
                Event::Snapshots(_, Ok(history)) => {
                    self.snapshots = history.snapshots;
                    self.snapshots.sort_by(|a, b| {
                        b.created_at
                            .cmp(&a.created_at)
                            .then_with(|| b.id.cmp(&a.id))
                    });
                    self.recovery = history.recovery;
                    if self.recovery.is_some() {
                        self.restore_pending = None;
                    }
                }
                Event::Snapshots(_, Err(error)) | Event::Alternates(_, Err(error)) => {
                    self.notice = error
                }
                Event::Alternates(_, Ok(items)) => {
                    self.alternates = items;
                    self.alternates.sort_by(|a, b| {
                        b.created_at
                            .cmp(&a.created_at)
                            .then_with(|| b.id.cmp(&a.id))
                    });
                }
                Event::Restored(root, Ok(())) => {
                    self.comparison = None;
                    self.list_versions(root);
                    self.notice = "Snapshot restored; a recovery snapshot was created.".into();
                    files.after_restore();
                }
                Event::Restored(_, Err(error)) => self.notice = format!("Restore failed: {error}"),
                Event::Report(_, id, _) if id != self.report_generation => {}
                Event::Report(_, _, Ok(report)) => self.report = report,
                Event::Report(_, _, Err(error)) => {
                    self.notice = format!("Analysis failed: {error}")
                }
            }
        }
    }

    fn job(
        &self,
        root: PathBuf,
        kind: ActionKind,
        work: impl FnOnce(PathBuf) -> Result<String, String> + Send + 'static,
    ) {
        let check = authorize(&self.engine, &self.binding, kind);
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let job_root = root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check()?;
                work(job_root)
            })
            .await
            .unwrap_or_else(|e| Err(format!("manuscript worker stopped: {e}")));
            let _ = tx.send(Event::Notice(root, kind, result)).await;
        });
    }
    fn snapshot(&self, files: &Files, root: PathBuf, alternate: bool) {
        let Some(reservation) = files.reserve_version() else {
            return;
        };
        let label = if alternate {
            self.alternate_label.trim().to_owned()
        } else {
            self.snapshot_label.trim().to_owned()
        };
        if label.is_empty() {
            return;
        }
        self.job(root, ActionKind::Versions, move |root| {
            let _reservation = reservation;
            (|| -> anyhow::Result<String> {
                let root = root.as_path();
                let book = qt_novel::Book::load(root)?;
                if alternate {
                    book.create_alternate(root, &label)
                        .map(|value| format!("Saved alternate {}", value.title))
                } else {
                    book.create_snapshot(root, &label)
                        .map(|value| format!("Saved snapshot {}", value.label))
                }
            })()
            .map_err(|e| e.to_string())
        });
    }
    fn list_versions(&self, root: PathBuf) {
        let snapshots_root = root.clone();
        let check = authorize(&self.engine, &self.binding, ActionKind::Versions);
        let tx = self.tx.clone();
        let engine = self.engine.clone();
        engine.spawn(async move {
            let r = snapshots_root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check()?;
                Ok(History {
                    recovery: qt_novel::Book::pending_restore(&r).map_err(|e| e.to_string())?,
                    snapshots: qt_novel::Book::list_snapshots(&r).map_err(|e| e.to_string())?,
                })
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::Snapshots(snapshots_root, result)).await;
        });
        let check = authorize(&self.engine, &self.binding, ActionKind::Versions);
        let tx = self.tx.clone();
        let engine = self.engine.clone();
        engine.spawn(async move {
            let r = root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check()?;
                qt_novel::Book::list_alternates(&r).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::Alternates(root, result)).await;
        });
    }
    fn restore(&mut self, files: &Files, root: PathBuf, request: Restore) {
        let Some(reservation) = files.reserve_version() else {
            self.notice = "Save open edits and wait for pending changes first.".into();
            return;
        };
        let check = authorize(&self.engine, &self.binding, ActionKind::Versions);
        let tx = self.tx.clone();
        let engine = self.engine.clone();
        engine.spawn(async move {
            let r = root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check()?;
                let _reservation = reservation;
                match request {
                    Restore::Recovery(id) => qt_novel::Book::recover_confirmed(&r, &id),
                    Restore::Reviewed(preview) => {
                        if preview.writer_style_revisions() != (None, None) {
                            _lease.require(ActionKind::WriterStyle).map_err(|_| "Enable Writer Style before restoring a version that changes the approved profile.".to_owned())?;
                        }
                        qt_novel::Book::restore_reviewed(&r, &preview).map(|_| ())
                    }
                }
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::Restored(root, result)).await;
        });
    }
    fn publish_book(&self, root: PathBuf, book: qt_novel::Book, format: &str) {
        let format = format.to_owned();
        self.job(root, ActionKind::Publish, move |root| {
            qt_novel::compile(&root, &book, &format)
                .map(|p| format!("Published {}", p.display()))
                .map_err(|e| e.to_string())
        });
    }
    fn install_prompts(&self, root: PathBuf) {
        self.job(root, ActionKind::Research, move |root| {
            qt_novel::Book::install_prompts(&root)
                .map(|_| "Writing prompts installed.".into())
                .map_err(|e| e.to_string())
        });
    }
    fn report(&mut self, root: PathBuf, book: qt_novel::Book, kind: String, query: String) {
        self.report_generation += 1;
        let id = self.report_generation;
        self.report.clear();
        let check = authorize(&self.engine, &self.binding, ActionKind::Research);
        let tx = self.tx.clone();
        let engine = self.engine.clone();
        engine.spawn(async move {
            let job_root = root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check()?;
                qt_novel::report(&job_root, &book, &kind, &query, None).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::Report(root, id, result)).await;
        });
    }
}
