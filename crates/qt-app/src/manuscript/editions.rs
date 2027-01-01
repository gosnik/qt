//! Portable reader packages and the private editorial inbox.
use super::{ActionKind, Files, UiBinding, editorial_job};
use anyhow::{Result, ensure};
use qt_novel::{Book, EditorialComment, FeedbackReview, FeedbackStatus, ReaderPackage};
use std::path::{Component, Path, PathBuf};

#[derive(PartialEq, Eq, Clone, Copy, Default)]
enum Page {
    #[default]
    Export,
    Compare,
    Reader,
    Feedback,
}

enum Operation {
    Export(String, String),
    Compare(String, String),
    Import(String, String, String),
    Refresh,
    Read(String),
    Send(String, String, String, Vec<EditorialComment>),
    Decide(Box<FeedbackReview>, FeedbackStatus),
}

enum Output {
    Exported(String),
    Comparison(String),
    Reader(ReaderPackage),
    Sent,
    Inbox(String, Vec<FeedbackReview>),
}

fn local(root: &Path, value: &str) -> Result<PathBuf> {
    let path = Path::new(value.trim());
    ensure!(
        !path.as_os_str().is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "Enter a project-relative path without .."
    );
    Ok(root.join(path))
}

fn edition_path(root: &Path, edition: &str) -> Result<PathBuf> {
    if matches!(edition.trim(), "" | ".") {
        Ok(root.to_owned())
    } else {
        local(root, edition)
    }
}

impl Operation {
    fn execute(self, root: &Path) -> Result<Output> {
        let notice = match self {
            Self::Export(story, path) => {
                qt_novel::export_reader_package(root, story.trim(), &local(root, &path)?)?;
                return Ok(Output::Exported(path));
            }
            Self::Compare(before, after) => {
                return Ok(Output::Comparison(qt_novel::compare_reader_packages(
                    &local(root, &before)?,
                    &local(root, &after)?,
                )?));
            }
            Self::Import(story, edition, file) => {
                let count = qt_novel::import_feedback(
                    root,
                    story.trim(),
                    &local(root, &edition)?,
                    &local(root, &file)?,
                )?;
                format!("Imported {count} new comments.")
            }
            Self::Refresh => "Feedback refreshed.".into(),
            Self::Read(edition) => {
                return Ok(Output::Reader(qt_novel::load_reader_package(
                    &edition_path(root, &edition)?,
                )?));
            }
            Self::Send(edition, revision, destination, comments) => {
                qt_novel::export_reviewed_feedback(
                    &edition_path(root, &edition)?,
                    &revision,
                    comments,
                    &local(root, &destination)?,
                )?;
                return Ok(Output::Sent);
            }
            Self::Decide(item, status) => {
                qt_novel::decide_feedback(root, &item, status)?;
                "Feedback decision saved.".into()
            }
        };
        Ok(Output::Inbox(notice, qt_novel::review_feedback(root)?))
    }
}

pub(super) struct Editions {
    page: Page,
    story_id: String,
    destination: String,
    before: String,
    after: String,
    edition: String,
    feedback_file: String,
    report: String,
    notice: String,
    feedback: Vec<FeedbackReview>,
    reader: Option<(String, ReaderPackage)>,
    reader_scene: usize,
    quote: String,
    comment: String,
    comments: Vec<EditorialComment>,
    exchange: String,
    pending: Option<async_channel::Receiver<Result<Output>>>,
}

impl Default for Editions {
    fn default() -> Self {
        Self {
            page: Page::Export,
            story_id: String::new(),
            destination: "reader-v1".into(),
            before: String::new(),
            after: String::new(),
            edition: String::new(),
            feedback_file: String::new(),
            report: String::new(),
            notice: String::new(),
            feedback: Vec::new(),
            reader: None,
            reader_scene: 0,
            quote: String::new(),
            comment: String::new(),
            comments: Vec::new(),
            exchange: "reader-feedback.json".into(),
            pending: None,
        }
    }
}

impl Editions {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: Option<&Book>,
    ) {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    Err(anyhow::anyhow!("Edition worker stopped."))
                }
            };
            self.pending = None;
            self.notice = match result {
                Ok(Output::Exported(path)) => {
                    if self.before.is_empty() {
                        self.before = path.clone();
                    } else {
                        self.after = path.clone();
                    }
                    self.edition = path.clone();
                    format!("Exported {path}")
                }
                Ok(Output::Comparison(report)) => {
                    self.report = report;
                    "Compared editions.".into()
                }
                Ok(Output::Reader(package)) => {
                    self.reader = Some((self.edition.clone(), package));
                    self.reader_scene = 0;
                    self.comments.clear();
                    self.quote.clear();
                    self.comment.clear();
                    "Reader edition opened.".into()
                }
                Ok(Output::Sent) => {
                    self.comments.clear();
                    format!("Exported reader comments to {}.", self.exchange)
                }
                Ok(Output::Inbox(message, items)) => {
                    self.feedback = items;
                    message
                }
                Err(error) => format!("{error:#}"),
            };
            files.manuscript_notice(&self.notice);
        }

        if book.is_none() {
            self.page = Page::Reader;
        } else {
            ui.horizontal_wrapped(|ui| {
                for (page, label) in [
                    (Page::Export, "Export"),
                    (Page::Compare, "Compare"),
                    (Page::Reader, "Read edition"),
                    (Page::Feedback, "Feedback"),
                ] {
                    if ui.selectable_value(&mut self.page, page, label).changed() {
                        self.notice.clear();
                    }
                }
            });
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        let mut request = None;
        if self.page == Page::Export || self.page == Page::Feedback {
            ui.label("Stable story ID");
            ui.add(egui::TextEdit::singleline(&mut self.story_id).hint_text("e.g. coast"));
        }
        match self.page {
            Page::Export => {
                ui.label("New folder in project");
                ui.text_edit_singleline(&mut self.destination);
                ui.weak("Only the saved reader story goes into this folder. Keep it unchanged for feedback.");
                if ui.button("Export reader edition").clicked() {
                    request = Some(Operation::Export(
                        self.story_id.clone(),
                        self.destination.clone(),
                    ));
                }
            }
            Page::Compare => {
                for (label, path) in [
                    ("Earlier edition folder", &mut self.before),
                    ("Later edition folder", &mut self.after),
                ] {
                    ui.label(label);
                    if ui.text_edit_singleline(path).changed() {
                        self.report.clear();
                    }
                }
                if ui.button("Compare editions").clicked() {
                    self.report.clear();
                    request = Some(Operation::Compare(self.before.clone(), self.after.clone()));
                }
                if !self.report.is_empty() {
                    ui.label(&self.report);
                }
            }
            Page::Reader => {
                ui.label("Published edition folder");
                ui.add(
                    egui::TextEdit::singleline(&mut self.edition)
                        .hint_text("Current project folder"),
                );
                if ui
                    .add_enabled(
                        self.comments.is_empty(),
                        egui::Button::new("Open reader edition"),
                    )
                    .clicked()
                {
                    request = Some(Operation::Read(self.edition.clone()));
                }
                if !self.comments.is_empty() {
                    ui.weak(
                        "Export or remove the current comments before opening another edition.",
                    );
                }
                if let Some((path, package)) = &self.reader {
                    ui.heading(&package.title);
                    ui.weak(format!("{} · {}", path, package.revision_id()));
                    egui::ComboBox::from_id_salt("reader-scene")
                        .selected_text(
                            package
                                .scenes
                                .get(self.reader_scene)
                                .map_or("Select scene", |scene| scene.title.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            for (index, scene) in package.scenes.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut self.reader_scene, index, &scene.title)
                                    .changed()
                                {
                                    self.quote.clear();
                                    self.comment.clear();
                                }
                            }
                        });
                    if let Some(scene) = package.scenes.get(self.reader_scene) {
                        ui.add(egui::Label::new(scene.markdown.as_str()).selectable(true));
                        ui.label("Exact passage from this scene");
                        ui.text_edit_multiline(&mut self.quote);
                        ui.label("Reader comment");
                        ui.text_edit_multiline(&mut self.comment);
                        if ui
                            .add_enabled(
                                !self.quote.trim().is_empty() && !self.comment.trim().is_empty(),
                                egui::Button::new("Add anchored comment"),
                            )
                            .clicked()
                        {
                            if let Err(error) = scene.feedback_line(&self.quote) {
                                self.notice = error.to_string();
                            } else {
                                let stamp = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_nanos();
                                self.comments.push(EditorialComment {
                                    id: format!("comment-{stamp}"),
                                    scene: scene.id.clone(),
                                    quote: std::mem::take(&mut self.quote),
                                    comment: std::mem::take(&mut self.comment),
                                });
                                self.notice = "Comment added to the reader exchange.".into();
                            }
                        }
                    }
                    for index in (0..self.comments.len()).rev() {
                        let item = &mut self.comments[index];
                        ui.push_id(&item.id, |ui| {
                            ui.separator();
                            ui.weak(format!("{} · {}", item.scene, item.quote));
                            ui.text_edit_multiline(&mut item.comment);
                        });
                        if ui.small_button("Remove comment").clicked() {
                            self.comments.remove(index);
                        }
                    }
                    ui.label("New feedback JSON in project");
                    ui.text_edit_singleline(&mut self.exchange);
                    if ui
                        .add_enabled(
                            !self.comments.is_empty(),
                            egui::Button::new("Export reader comments"),
                        )
                        .clicked()
                    {
                        request = Some(Operation::Send(
                            path.clone(),
                            package.revision_id(),
                            self.exchange.clone(),
                            self.comments.clone(),
                        ));
                    }
                }
            }
            Page::Feedback => {
                ui.label("Original edition folder");
                ui.text_edit_singleline(&mut self.edition);
                ui.label("Feedback JSON in project");
                ui.text_edit_singleline(&mut self.feedback_file);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Import feedback").clicked() {
                        request = Some(Operation::Import(
                            self.story_id.clone(),
                            self.edition.clone(),
                            self.feedback_file.clone(),
                        ));
                    }
                    if ui.button("Refresh inbox").clicked() {
                        request = Some(Operation::Refresh);
                    }
                });
                for item in &self.feedback {
                    ui.push_id(item.id(), |ui| {
                        ui.separator();
                        ui.label(item.report());
                        if let Some(scene) =
                            book.and_then(|b| b.scenes.iter().find(|s| s.id == item.scene_id()))
                        {
                            if let Some((line, revision)) = item.resolved_source() {
                                if ui
                                    .link(format!("Open {} · line {line}", scene.title))
                                    .clicked()
                                {
                                    files.load_checked_line(scene.path(), revision, line);
                                }
                            } else if ui
                                .link(format!("Open {} without anchor", scene.title))
                                .clicked()
                            {
                                files.open_source(scene.path());
                            }
                        }
                        if item.status() == FeedbackStatus::Pending {
                            ui.horizontal_wrapped(|ui| {
                                for (label, status) in [
                                    ("Mark addressed", FeedbackStatus::Addressed),
                                    ("Dismiss", FeedbackStatus::Dismissed),
                                ] {
                                    if ui.small_button(label).clicked() {
                                        request =
                                            Some(Operation::Decide(Box::new(item.clone()), status));
                                    }
                                }
                            });
                        } else if ui.small_button("Reopen").clicked() {
                            request = Some(Operation::Decide(
                                Box::new(item.clone()),
                                FeedbackStatus::Pending,
                            ));
                        }
                    });
                }
            }
        }
        if let Some(request) = request {
            let result = if let Some(book) = book {
                editorial_job(
                    engine,
                    binding,
                    ActionKind::Editions,
                    files,
                    book,
                    move |root, _| request.execute(root),
                )
            } else {
                standalone_reader(engine, binding, files, request)
            };
            match result {
                Ok(rx) => self.pending = Some(rx),
                Err(error) => self.notice = error,
            }
        }
    }
}

/// A published edition has no author book to lock. Keep the same live grant
/// and file reservation, and permit only reading and a new feedback file.
fn standalone_reader(
    engine: &qt_core::Engine,
    binding: &Option<UiBinding>,
    files: &Files,
    request: Operation,
) -> Result<async_channel::Receiver<Result<Output>>, String> {
    if !matches!(request, Operation::Read(_) | Operation::Send(..)) {
        return Err("This action requires an author manuscript.".into());
    }
    let reservation = files
        .reserve_version()
        .ok_or("Save open edits and wait for pending changes first.")?;
    let check = super::authorize(engine, binding, ActionKind::Editions);
    let root = engine.cwd().to_owned();
    let (tx, rx) = async_channel::bounded(1);
    engine.spawn(async move {
        let result = tokio::task::spawn_blocking(move || {
            let _reservation = reservation;
            let _lease = check().map_err(anyhow::Error::msg)?;
            request.execute(&root)
        })
        .await
        .unwrap_or_else(|e| Err(e.into()));
        let _ = tx.send(result).await;
    });
    Ok(rx)
}
