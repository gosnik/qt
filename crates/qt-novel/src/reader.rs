//! Read-only traversal of a saved manuscript.
//!
//! The reader deliberately owns a snapshot of the saved project.  It never mutates route
//! metadata or prose, which keeps previewing safe while an author is diagnosing a graph.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};

use crate::{Book, Choice, StoryStructure};
mod routes;
pub use routes::ReadingRoute;
pub use routes::review::*;

/// A saved manuscript prepared for a read-only preview.
#[derive(Clone, Debug)]
pub struct Reader {
    book: Book,
    prose: BTreeMap<String, String>,
    structure: Option<StoryStructure>,
}

/// One place the preview can display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReaderPage {
    /// A manuscript scene and the choices available from it.
    Scene {
        id: String,
        title: String,
        markdown: String,
        choices: Vec<Choice>,
        /// Number of graph choices hidden because this route lacks their requirements.
        blocked: usize,
        ending: bool,
        dead_end: bool,
    },
    /// A route referred to a scene which is not in the saved manifest.
    MissingScene { id: String },
    /// A graph exists but does not declare where reading begins.
    MissingEntry,
}

impl Reader {
    /// Reads the saved manifest, graph, and Markdown once for a stable preview snapshot.
    pub fn load(root: &Path) -> Result<Self> {
        Self::with_snapshot_lock(root, || Self::read_snapshot(root))
    }

    fn with_snapshot_lock<T>(root: &Path, read: impl FnOnce() -> Result<T>) -> Result<T> {
        // Do not create a lock file when previewing a read-only project. If a
        // first writer creates it while we read, discard the potentially mixed snapshot.
        let lock_path = root.join(".qt/book.lock");
        crate::book::ensure_no_symlink_components(&lock_path)?;
        let lock = match std::fs::File::open(&lock_path) {
            Ok(file) => {
                file.try_lock_shared()
                    .context("Another editor is updating this novel. Try preview again shortly")?;
                Some(file)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let result = read();
        ensure!(
            lock.is_some() || !lock_path.try_exists()?,
            "The novel changed while opening the preview. Try again."
        );
        result
    }

    pub(crate) fn read_snapshot(root: &Path) -> Result<Self> {
        ensure!(
            Book::pending_restore(root)?.is_none(),
            "Finish restoring the novel before previewing"
        );
        let book = Book::load(root)?;
        let prose = book
            .scenes
            .iter()
            .map(|scene| {
                let path = root.join(scene.path());
                let metadata = std::fs::symlink_metadata(&path)?;
                ensure!(
                    metadata.file_type().is_file(),
                    "{} must be a regular file",
                    path.display()
                );
                Ok((scene.id.clone(), scene.read(root)?))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            book,
            prose,
            structure: StoryStructure::load(root)?,
        })
    }

    /// Returns the graph entry, or the first manuscript scene for a linear book.
    pub fn start(&self) -> ReaderPage {
        self.route()
            .map_or(ReaderPage::MissingEntry, |route| self.route_page(&route))
    }

    pub(crate) fn manuscript(&self) -> (&Book, &BTreeMap<String, String>) {
        (&self.book, &self.prose)
    }

    fn entry(&self) -> Option<&str> {
        match &self.structure {
            Some(graph) => graph.entry.as_deref(),
            None => self.book.scenes.first().map(|s| s.id.as_str()),
        }
    }

    /// Looks up a route destination without following it implicitly.
    pub fn page(&self, id: &str) -> ReaderPage {
        let Some(scene) = self.book.scenes.iter().find(|scene| scene.id == id) else {
            return ReaderPage::MissingScene { id: id.to_owned() };
        };
        let (choices, ending, dead_end) = match &self.structure {
            Some(structure) => {
                let choices = structure.choices.get(id).cloned().unwrap_or_default();
                let ending = structure.endings.contains(id);
                let dead_end = !ending && choices.is_empty();
                (choices, ending, dead_end)
            }
            None => {
                let choices = self
                    .book
                    .scenes
                    .iter()
                    .position(|candidate| candidate.id == id)
                    .and_then(|index| self.book.scenes.get(index + 1))
                    .map(|next| {
                        vec![Choice {
                            label: "Continue".into(),
                            to: next.id.clone(),
                            requires: Default::default(),
                            rules: Default::default(),
                            extra: BTreeMap::new(),
                        }]
                    })
                    .unwrap_or_default();
                let last = choices.is_empty();
                (choices, last, false)
            }
        };
        ReaderPage::Scene {
            id: scene.id.clone(),
            title: scene.title.clone(),
            markdown: self.prose.get(id).cloned().unwrap_or_default(),
            choices,
            blocked: 0,
            ending,
            dead_end,
        }
    }

    /// Returns the route's current scene with choices unavailable to that route hidden.
    /// `page` remains the raw graph view for diagnostics and author inspection.
    pub fn route_page(&self, route: &ReadingRoute) -> ReaderPage {
        let mut page = self.page(route.current());
        let ReaderPage::Scene {
            choices, blocked, ..
        } = &mut page
        else {
            return page;
        };
        let state = route.replay(self);
        let raw_count = choices.len();
        choices.retain(|choice| state.as_ref().is_ok_and(|s| s.allows(choice)));
        *blocked = raw_count - choices.len();
        page
    }

    /// Graph diagnostics are surfaced to readers without attempting to repair the project.
    pub fn diagnostics(&self) -> Vec<String> {
        self.structure
            .as_ref()
            .map(|structure| structure.diagnostics(&self.book))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn book(root: &Path) -> Book {
        let mut book = Book::create(root, "Routes").unwrap();
        book.add_scene(root, "Second").unwrap();
        for scene in &book.scenes {
            fs::write(root.join(scene.path()), format!("# {}", scene.title)).unwrap();
        }
        book
    }

    #[test]
    fn preview_neither_writes_to_a_fresh_book_nor_reads_during_a_restore() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        book(root);
        Reader::load(root)?;
        assert!(!root.join(".qt/book.lock").exists());
        crate::with_book_lock(root, |root| {
            assert!(
                Reader::load(root)
                    .unwrap_err()
                    .to_string()
                    .contains("Another editor")
            );
            Ok(())
        })?;
        Reader::load(root)?;
        Ok(())
    }

    #[test]
    fn linear_books_start_at_first_scene_and_continue_in_manifest_order() {
        let temp = tempfile::tempdir().unwrap();
        let book = book(temp.path());
        let reader = Reader::load(temp.path()).unwrap();
        let ReaderPage::Scene { id, choices, .. } = reader.start() else {
            panic!("expected first scene");
        };
        assert_eq!(id, book.scenes[0].id);
        assert_eq!(choices[0].label, "Continue");
        assert_eq!(choices[0].to, book.scenes[1].id);
    }

    #[test]
    fn graph_preview_preserves_loops_and_reports_missing_targets_and_dead_ends() {
        let temp = tempfile::tempdir().unwrap();
        let book = book(temp.path());
        let first = &book.scenes[0].id;
        let second = &book.scenes[1].id;
        let mut graph = StoryStructure::default();
        graph.set_entry(first);
        graph.add_choice(first, "Loop", first).unwrap();
        graph.add_choice(first, "Broken", "gone").unwrap();
        graph.save(temp.path()).unwrap();

        let reader = Reader::load(temp.path()).unwrap();
        let ReaderPage::Scene { choices, .. } = reader.start() else {
            panic!("expected graph entry");
        };
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.to.as_str())
                .collect::<Vec<_>>(),
            vec![first.as_str(), "gone"]
        );
        assert!(matches!(
            reader.page("gone"),
            ReaderPage::MissingScene { .. }
        ));
        assert!(
            reader
                .diagnostics()
                .iter()
                .any(|message| message.contains("targets missing scene `gone`"))
        );
        let ReaderPage::Scene { dead_end, .. } = reader.page(second) else {
            panic!("expected second scene");
        };
        assert!(dead_end);
    }

    #[test]
    fn graph_without_entry_does_not_silently_choose_a_route() {
        let temp = tempfile::tempdir().unwrap();
        let book = book(temp.path());
        let mut graph = StoryStructure::default();
        graph
            .add_choice(&book.scenes[0].id, "Next", &book.scenes[1].id)
            .unwrap();
        graph.save(temp.path()).unwrap();
        assert!(matches!(
            Reader::load(temp.path()).unwrap().start(),
            ReaderPage::MissingEntry
        ));
    }
}
