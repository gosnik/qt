//! Safe, on-demand reader exports and inert Twine/Twee import.
//!
//! The inspector deliberately accepts only paths below the open project.  The
//! novel crate performs the second, filesystem-level symlink and no-clobber
//! checks while holding the manuscript lock.

use super::{ActionKind, Files, UiBinding, editorial_job};
use anyhow::{Result, ensure};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Reader,
    Twee,
    Route,
    Bible,
    Import,
}

enum Request {
    Twee { story: String, destination: String },
    Html { story: String, destination: String },
    Route { name: String, destination: String },
    Bible { story: String, destination: String },
    CheckBible { story: String, folder: String },
    Import { source: String, destination: String },
}

/// Reject absolute paths, parent traversal, and empty values before reaching
/// the worker.  `qt_novel` additionally refuses symlink components.
pub(super) fn project_path(root: &Path, value: &str) -> Result<PathBuf> {
    let relative = Path::new(value.trim());
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|component| matches!(component, Component::Normal(_))),
        "Enter a project-relative path without . or .."
    );
    Ok(root.join(relative))
}

impl Request {
    /// Called inside `editorial_job`, which already owns the book lock and has
    /// confirmed the saved book is still the one the author saw.
    fn execute(self, root: &Path, _book: &qt_novel::Book) -> Result<String> {
        match self {
            Self::Twee { story, destination } => {
                let path = project_path(root, &destination)?;
                qt_novel::export_twee(root, story.trim(), &path)?;
                Ok(format!("Exported Twee source to {}", destination.trim()))
            }
            Self::Html { story, destination } => {
                let destination = project_path(root, &destination)?;
                qt_novel::export_interactive_html(root, story.trim(), &destination)?;
                Ok(format!(
                    "Published offline reader: {destination}",
                    destination = destination
                        .strip_prefix(root)
                        .unwrap_or(&destination)
                        .display()
                ))
            }
            Self::Route { name, destination } => {
                let destination = project_path(root, &destination)?;
                let route = qt_novel::ReadingRoute::load_checkpoint(root, name.trim())?;
                qt_novel::export_route_markdown(root, &route, &destination)?;
                Ok(format!(
                    "Published route `{}`: {}",
                    name.trim(),
                    destination
                        .strip_prefix(root)
                        .unwrap_or(&destination)
                        .display()
                ))
            }
            Self::CheckBible { story, folder } => {
                let path = project_path(root, &folder)?;
                let bible = qt_novel::load_author_bible(&path)?;
                ensure!(
                    bible.story_id == story.trim(),
                    "This author bible belongs to a different story. Check the stable story ID."
                );
                Ok(format!(
                    "Verified {} · {} · schema {}\n{} scenes · {} entities · {} relationships · {} notes · {} threads · {} arcs · {} plans",
                    folder.trim(),
                    bible.story_id,
                    bible.schema,
                    bible.scenes.len(),
                    bible.entities.len(),
                    bible.relationships.len(),
                    bible.notes.len(),
                    bible.threads.len(),
                    bible.arcs.len(),
                    bible.plans.len()
                ))
            }
            Self::Bible { story, destination } => {
                let destination = project_path(root, &destination)?;
                qt_novel::export_author_bible(root, story.trim(), &destination)?;
                Ok(format!(
                    "Published private author bible: {}",
                    destination
                        .strip_prefix(root)
                        .unwrap_or(&destination)
                        .display()
                ))
            }
            Self::Import {
                source,
                destination,
            } => {
                let source = project_path(root, &source)?;
                let destination = project_path(root, &destination)?;
                ensure!(
                    !destination.exists(),
                    "Choose a new project folder; imports never use an existing folder."
                );
                let (book, warnings) = qt_novel::import_twine(&source, &destination)?;
                let mut message = format!(
                    "Imported `{}` into {}.",
                    book.title,
                    destination
                        .strip_prefix(root)
                        .unwrap_or(&destination)
                        .display()
                );
                if !warnings.is_empty() {
                    message.push_str(&format!(
                        " {} warning(s); see research/import-report.md.",
                        warnings.len()
                    ));
                }
                Ok(message)
            }
        }
    }
}

/// Publishing is intentionally narrow: the ordinary manuscript formats remain
/// on the host's existing Publish surface, while this page handles the reader
/// and author-only artifacts that have distinct safety and privacy contracts.
pub(super) struct Publishing {
    page: Page,
    story_id: String,
    html_destination: String,
    twee_destination: String,
    route_name: String,
    route_destination: String,
    bible_destination: String,
    import_source: String,
    import_destination: String,
    notice: String,
    pending: Option<async_channel::Receiver<Result<String>>>,
}

impl Default for Publishing {
    fn default() -> Self {
        Self {
            page: Page::default(),
            story_id: String::new(),
            html_destination: "reader.html".into(),
            twee_destination: "story.twee".into(),
            route_name: String::new(),
            route_destination: "selected-route.md".into(),
            bible_destination: "author-bible".into(),
            import_source: String::new(),
            import_destination: "imported-story".into(),
            notice: String::new(),
            pending: None,
        }
    }
}

impl Publishing {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: &qt_novel::Book,
    ) {
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.disable();
                }
                Ok(Ok(message)) => {
                    self.notice = message;
                    self.pending = None;
                    files.manuscript_notice(&self.notice);
                }
                Ok(Err(error)) => {
                    self.notice = format!("{error:#}");
                    self.pending = None;
                    files.manuscript_notice(&self.notice);
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.notice = "Publishing worker stopped.".into();
                    self.pending = None;
                }
            }
        }

        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Page::Reader, "Offline reader"),
                (Page::Route, "Named route"),
                (Page::Bible, "Author bible"),
                (Page::Twee, "Export Twee"),
                (Page::Import, "Static Twine import"),
            ] {
                if ui.selectable_value(&mut self.page, page, label).changed() {
                    self.notice.clear();
                }
            }
        });
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }

        let request = match self.page {
            Page::Reader => self.reader_ui(ui),
            Page::Twee => {
                self.story_id(ui);
                ui.label("New Twee file in project");
                ui.text_edit_singleline(&mut self.twee_destination);
                ui.weak("Plain passages and static choices. Use Offline reader for conditions, effects or alternate prose.");
                ui.button("Export Twee source")
                    .clicked()
                    .then(|| Request::Twee {
                        story: self.story_id.clone(),
                        destination: self.twee_destination.clone(),
                    })
            }
            Page::Route => self.route_ui(ui),
            Page::Bible => self.bible_ui(ui),
            Page::Import => self.import_ui(ui),
        };
        if let Some(request) = request {
            match editorial_job(
                engine,
                binding,
                ActionKind::Publishing,
                files,
                book,
                move |root, book| request.execute(root, book),
            ) {
                Ok(receiver) => self.pending = Some(receiver),
                Err(error) => self.notice = error,
            }
        }
    }

    fn story_id(&mut self, ui: &mut egui::Ui) {
        ui.label("Stable story ID");
        if ui
            .add(egui::TextEdit::singleline(&mut self.story_id).hint_text("e.g. coast"))
            .changed()
        {
            self.notice.clear();
        }
    }

    fn reader_ui(&mut self, ui: &mut egui::Ui) -> Option<Request> {
        self.story_id(ui);
        ui.label("New HTML file in project");
        ui.text_edit_singleline(&mut self.html_destination);
        ui.weak("One self-contained, offline reader. It contains no notebook, drafts, research or history.");
        ui.button("Publish offline reader")
            .clicked()
            .then(|| Request::Html {
                story: self.story_id.clone(),
                destination: self.html_destination.clone(),
            })
    }

    fn route_ui(&mut self, ui: &mut egui::Ui) -> Option<Request> {
        ui.label("Saved route name");
        ui.add(egui::TextEdit::singleline(&mut self.route_name).hint_text("e.g. peaceful ending"));
        ui.label("New Markdown file in project");
        ui.text_edit_singleline(&mut self.route_destination);
        ui.weak("The route is revalidated against the saved manuscript before export. Repeated visits remain repeated.");
        ui.button("Publish selected route")
            .clicked()
            .then(|| Request::Route {
                name: self.route_name.clone(),
                destination: self.route_destination.clone(),
            })
    }

    fn bible_ui(&mut self, ui: &mut egui::Ui) -> Option<Request> {
        self.story_id(ui);
        ui.label("Author bible folder in project");
        if ui
            .text_edit_singleline(&mut self.bible_destination)
            .changed()
        {
            self.notice.clear();
        }
        ui.weak("Private, versioned author reference. It is separate from every reader export. Legacy notebook entries may receive stable IDs on disk.");
        if ui
            .button("Publish author bible")
            .on_hover_text("Creates a new folder. Existing files are never replaced.")
            .clicked()
        {
            return Some(Request::Bible {
                story: self.story_id.clone(),
                destination: self.bible_destination.clone(),
            });
        }
        ui.button("Verify saved bible")
            .on_hover_text("Reopen the folder and check the story ID and references without changing the notebook.")
            .clicked()
            .then(|| Request::CheckBible {
                story: self.story_id.clone(),
                folder: self.bible_destination.clone(),
            })
    }

    fn import_ui(&mut self, ui: &mut egui::Ui) -> Option<Request> {
        ui.label("Twine 2 HTML or Twee 3 source in this project");
        ui.add(
            egui::TextEdit::singleline(&mut self.import_source)
                .hint_text("imports/story.html or story.twee"),
        );
        ui.label("New project folder");
        ui.text_edit_singleline(&mut self.import_destination);
        ui.weak("The importer reads passages only: scripts, styles and macros are never executed. It will not overwrite a project.");
        ui.button("Import story")
            .clicked()
            .then(|| Request::Import {
                source: self.import_source.clone(),
                destination: self.import_destination.clone(),
            })
    }
}
