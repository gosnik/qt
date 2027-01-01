//! In-memory exchange of exact open-document revisions. No disk writes.
use super::{DocumentVersion, Documents, Revision, StaleEdit};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

/// A replacement tied to one exact open document state.
#[derive(Clone, Debug)]
pub struct DraftChange {
    pub path: PathBuf,
    pub version: DocumentVersion,
    pub text: String,
}

impl Documents {
    /// Apply all replacements after preflight, returning an ordered inverse.
    /// Undo and redo are exchanges and must pass the same revision checks.
    pub fn exchange(&mut self, changes: Vec<DraftChange>) -> Result<Vec<DraftChange>, StaleEdit> {
        if changes.is_empty() {
            return Err(StaleEdit);
        }
        let mut paths = BTreeSet::new();
        for change in &changes {
            if !paths.insert(&change.path) {
                return Err(StaleEdit);
            }
            let doc = self.open.get(&change.path).ok_or(StaleEdit)?;
            if doc.version() != change.version || doc.saving() || doc.conflict() {
                return Err(StaleEdit);
            }
        }
        let mut inverse = Vec::with_capacity(changes.len());
        for change in changes {
            // Preflight and application share this exclusive borrow, so the
            // document cannot disappear or change between the two phases.
            let doc = self.open.get_mut(&change.path).expect("preflight document");
            Arc::make_mut(&mut doc.validity);
            doc.revision = Revision::fresh();
            let previous = std::mem::replace(&mut doc.text, change.text);
            inverse.push(DraftChange {
                path: change.path,
                version: doc.version(),
                text: previous,
            });
        }
        Ok(inverse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_files::EditorFile;
    use std::path::Path;

    fn setup() -> Documents {
        let mut docs = Documents::new(Path::new("project"));
        for (path, text) in [("a.md", "A🌊"), ("b.md", "Bé")] {
            docs.open(EditorFile {
                path: path.into(),
                contents: text.into(),
            });
        }
        docs
    }
    fn change(docs: &Documents, path: &str, text: &str) -> DraftChange {
        DraftChange {
            path: path.into(),
            version: docs.get(Path::new(path)).unwrap().version(),
            text: text.into(),
        }
    }
    fn text<'a>(docs: &'a Documents, path: &str) -> &'a str {
        docs.get(Path::new(path)).unwrap().text()
    }
    #[test]
    fn exchange_round_trips_two_drafts_and_invalidates_markers() {
        let mut docs = setup();
        let marker = docs.get(Path::new("a.md")).unwrap().revision_marker();
        let changes = vec![
            change(&docs, "b.md", "B changed"),
            change(&docs, "a.md", "A changed"),
        ];
        let inverse = docs.exchange(changes).unwrap();
        assert_eq!(
            inverse.iter().map(|v| v.path.as_path()).collect::<Vec<_>>(),
            [Path::new("b.md"), Path::new("a.md")]
        );
        assert!(marker.upgrade().is_none());
        assert_eq!(
            (text(&docs, "a.md"), text(&docs, "b.md")),
            ("A changed", "B changed")
        );
        let redo = docs.exchange(inverse).unwrap();
        assert_eq!((text(&docs, "a.md"), text(&docs, "b.md")), ("A🌊", "Bé"));
        docs.exchange(redo).unwrap();
        assert_eq!(
            (text(&docs, "a.md"), text(&docs, "b.md")),
            ("A changed", "B changed")
        );
    }
    #[test]
    fn stale_inverse_cannot_partially_undo() {
        let mut docs = setup();
        let inverse = docs
            .exchange(vec![
                change(&docs, "a.md", "A new"),
                change(&docs, "b.md", "B new"),
            ])
            .unwrap();
        let b = docs.get_mut(Path::new("b.md")).unwrap();
        b.edit(b.revision(), |text| text.push('!')).unwrap();
        let a_version = docs.get(Path::new("a.md")).unwrap().version();
        let marker = docs.get(Path::new("a.md")).unwrap().revision_marker();
        assert!(docs.exchange(inverse).is_err());
        assert_eq!(text(&docs, "a.md"), "A new");
        assert_eq!(docs.get(Path::new("a.md")).unwrap().version(), a_version);
        assert!(marker.upgrade().is_some());
        assert_eq!(text(&docs, "b.md"), "B new!");
    }

    #[test]
    fn stale_duplicate_missing_saving_and_conflict_refuse_all() {
        let mut docs = setup();
        let original = vec![
            change(&docs, "a.md", "A new"),
            change(&docs, "b.md", "B new"),
        ];
        let b = docs.get_mut(Path::new("b.md")).unwrap();
        b.edit(b.revision(), |text| text.push('!')).unwrap();
        b.edit(b.revision(), |text| {
            text.pop();
        })
        .unwrap();
        assert!(docs.exchange(original.clone()).is_err());
        assert_eq!(text(&docs, "a.md"), "A🌊");
        assert!(docs.close(Path::new("b.md")));
        docs.open(EditorFile {
            path: "b.md".into(),
            contents: "Bé".into(),
        });
        assert!(docs.exchange(original).is_err());
        let duplicate = change(&docs, "a.md", "X");
        assert!(docs.exchange(vec![duplicate.clone(), duplicate]).is_err());
        assert!(docs.exchange(vec![]).is_err());
        let mut missing = change(&docs, "a.md", "X");
        missing.path = "missing.md".into();
        assert!(
            docs.exchange(vec![change(&docs, "a.md", "Y"), missing])
                .is_err()
        );
        let b = docs.get_mut(Path::new("b.md")).unwrap();
        b.edit(b.revision(), |text| text.push('!')).unwrap();
        let save = b.request_save().unwrap();
        assert!(
            docs.exchange(vec![change(&docs, "a.md", "Y"), change(&docs, "b.md", "Z")])
                .is_err()
        );
        let b = docs.get_mut(Path::new("b.md")).unwrap();
        b.finish_save(&save, false);
        let disk = b.disk_revision();
        assert!(matches!(
            b.observe_disk(disk, "external".into()),
            super::super::DiskUpdate::Conflict
        ));
        assert!(
            docs.exchange(vec![change(&docs, "a.md", "Y"), change(&docs, "b.md", "Z")])
                .is_err()
        );
        assert_eq!(text(&docs, "a.md"), "A🌊");
    }
}
