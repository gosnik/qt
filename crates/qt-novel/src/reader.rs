//! Read-only traversal of a saved manuscript.
//!
//! The reader deliberately owns a snapshot of the saved project.  It never mutates route
//! metadata or prose, which keeps previewing safe while an author is diagnosing a graph.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};

use crate::{Book, Choice, StoryStructure};
pub(crate) mod contracts;
pub use contracts::{
    ContractCheck, ContractPin, ContractReview, EmotionCheck, EmotionRule, PassageContract,
};
mod coverage;
mod facts;
pub use coverage::*;
mod playtest;
pub use playtest::*;
mod routes;
pub(crate) mod threads;
pub use threads::*;
mod variants;
pub use facts::*;
pub use routes::convergence::*;
pub use routes::model_reader::*;
pub use routes::review::*;
pub use routes::{ReadingRoute, RouteAction, RouteVisit};
pub use variants::*;

/// A saved manuscript prepared for a read-only preview.
#[derive(Clone, Debug)]
pub struct Reader {
    book: Book,
    prose: BTreeMap<String, String>,
    pub(crate) structure: Option<StoryStructure>,
    pub(crate) stale_variants: std::collections::BTreeSet<String>,
    revisions: Option<std::sync::Arc<routes::revisions::Revisions>>,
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

    pub(crate) fn with_snapshot_lock<T>(
        root: &Path,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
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
        let prose: BTreeMap<String, String> = book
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
        let structure = StoryStructure::load(root)?;
        let revisions = structure
            .as_ref()
            .map(routes::revisions::Revisions::build)
            .transpose()?
            .map(std::sync::Arc::new);
        // Compute each approval digest once, even on a long looping route.
        let mut stale_variants = std::collections::BTreeSet::new();
        if let (Some(graph), Some(revisions)) = (&structure, &revisions)
            && !graph.variants.is_empty()
        {
            let conditions = revisions.conditions()?;
            for id in graph.variants.keys() {
                if prose
                    .get(id)
                    .is_none_or(|base| graph.approved_variant(id, base, &conditions).is_err())
                {
                    stale_variants.insert(id.clone());
                }
            }
        }
        Ok(Self {
            stale_variants,
            book,
            prose,
            structure,
            revisions,
        })
    }

    /// Returns the graph entry, or the first manuscript scene for a linear book.
    pub fn start(&self) -> ReaderPage {
        self.route()
            .map_or(ReaderPage::MissingEntry, |route| self.route_page(&route))
    }

    /// Snapshot titles without copying scene prose.
    pub fn scene_titles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.book
            .scenes
            .iter()
            .filter(|s| !s.title.trim().is_empty())
            .map(|s| (s.id.as_str(), s.title.as_str()))
    }

    /// Resolve a saved preview link only while the same scene still has the
    /// original source and content. The editor rechecks the digest on read.
    pub fn verified_source(&self, root: &Path, id: &str) -> Result<crate::story_context::Source> {
        Self::with_snapshot_lock(root, || {
            ensure!(
                Book::pending_restore(root)?.is_none(),
                "Finish restoring the manuscript first."
            );
            let path = self
                .book
                .scenes
                .iter()
                .find(|s| s.id == id)
                .context("Unknown preview scene")?
                .path();
            let expected = self.prose.get(id).context("Missing preview prose")?;
            let book = Book::load(root)?;
            let scene = book
                .scenes
                .iter()
                .find(|s| s.id == id)
                .context("Scene removed. Restart preview.")?;
            ensure!(
                scene.path() == path && scene.read(root)? == *expected,
                "Scene source changed. Restart preview."
            );
            Ok(crate::story_context::Source {
                path,
                span: None,
                revision: crate::writer_profile::digest(expected),
            })
        })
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

    fn linear_choice(&self, id: &str) -> Option<Choice> {
        let index = self.book.scenes.iter().position(|scene| scene.id == id)?;
        let next = self.book.scenes.get(index + 1)?;
        Some(Self::continue_to(&next.id))
    }

    fn continue_to(id: &str) -> Choice {
        Choice {
            label: "Continue".into(),
            to: id.to_owned(),
            requires: Default::default(),
            rules: Default::default(),
            extra: BTreeMap::new(),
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
                let choices = self.linear_choice(id).into_iter().collect::<Vec<_>>();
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
        self.route_page_and_state(route).0
    }

    /// Resolve the page and held inventory from the same validated replay.
    pub fn route_page_with_inventory(
        &self,
        route: &ReadingRoute,
    ) -> (ReaderPage, Result<BTreeMap<String, String>>) {
        let (page, state) = self.route_page_and_state(route);
        let inventory = if self
            .structure
            .as_ref()
            .is_some_and(|g| !g.inventory_items.is_empty())
        {
            state.map(|state| self.inventory_from_state(&state))
        } else {
            Ok(BTreeMap::new())
        };
        (page, inventory)
    }

    fn inventory_from_state(
        &self,
        state: &crate::structure::RouteState<'_>,
    ) -> BTreeMap<String, String> {
        self.structure
            .iter()
            .flat_map(|graph| &graph.inventory_items)
            .filter(|(id, _)| state.flags.contains(id.as_str()))
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect()
    }

    fn route_page_and_state<'a>(
        &'a self,
        route: &'a ReadingRoute,
    ) -> (ReaderPage, Result<crate::structure::RouteState<'a>>) {
        let mut page = self.page(route.current());
        let state = route.replay(self);
        let ReaderPage::Scene {
            choices,
            blocked,
            markdown,
            ..
        } = &mut page
        else {
            return (page, state);
        };
        if let Ok(state) = &state {
            *markdown = match self.render_visit(route.current(), state) {
                Ok(text) => text.to_owned(),
                Err(error) => format!("⚠ {error}"),
            };
        } else {
            // Base prose can itself be conditional on arriving without an item.
            *markdown = "This route changed. Restart preview to read this scene.".into();
        }
        let raw_count = choices.len();
        choices.retain(|choice| state.as_ref().is_ok_and(|s| s.allows(choice)));
        *blocked = raw_count - choices.len();
        (page, state)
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
