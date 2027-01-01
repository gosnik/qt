//! Queue only revisions produced by local prose edits. Recovery, tab focus,
//! external reloads and opening a file never schedule a write.
use super::*;

#[derive(Default)]
pub(super) struct Autosave {
    edits: HashMap<PathBuf, (Revision, Instant)>,
}
impl Autosave {
    pub(super) fn note_edit(&mut self, path: &Path, revision: Revision) {
        let delay = Duration::from_secs(2);
        self.edits
            .insert(path.to_owned(), (revision, Instant::now() + delay));
    }
}

impl Files {
    pub(super) fn autosave_tick(&mut self) {
        if self.engine.is_ssh_project() || !self.reading.autosave_enabled() {
            self.autosave.edits.clear();
            return;
        }
        if self.saving() || self.autosave.edits.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut due = Vec::new();
        self.autosave.edits.retain(|path, (revision, deadline)| {
            if *deadline > now {
                return true;
            }
            if self
                .documents
                .get(path)
                .is_some_and(|doc| doc.revision() == *revision && doc.dirty() && !doc.conflict())
            {
                due.push(path.clone());
            }
            false
        });
        for path in due {
            self.save_document(&path);
        }
    }
}
