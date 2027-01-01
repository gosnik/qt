//! Host-side navigation for an already authorized, open document. These
//! values are process-local. They confer no access to a file or a document.
use super::{DocumentAnchor, DocumentVersion};

pub struct NavigationRow {
    pub label: String,
    pub anchor: DocumentAnchor,
}

impl NavigationRow {
    pub fn new(version: DocumentVersion, label: &str, span: [usize; 2]) -> Self {
        let label = match label.char_indices().nth(256) {
            Some((end, _)) => format!("{}…", &label[..end]),
            None => label.to_owned(),
        };
        Self {
            label,
            anchor: version.anchor(span),
        }
    }
}

/// Project a bounded window of an index without exposing the source text,
/// private index fields or a path-based read operation.
pub struct NavigationPage {
    pub rows: Vec<NavigationRow>,
    pub next: Option<usize>,
}

impl NavigationPage {
    pub const LIMIT: usize = 128;

    pub fn read<T>(
        version: DocumentVersion,
        index: &[T],
        start: usize,
        count: usize,
        describe: impl Fn(&T) -> (&str, [usize; 2]),
    ) -> Self {
        let start = start.min(index.len());
        let end = start
            .saturating_add(count.min(Self::LIMIT))
            .min(index.len());
        let rows = index[start..end]
            .iter()
            .map(|item| {
                let (label, span) = describe(item);
                NavigationRow::new(version, label, span)
            })
            .collect();
        Self {
            rows,
            next: (start < end && end < index.len()).then_some(end),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::Documents, editor_files::EditorFile};
    use std::path::Path;

    #[test]
    fn bounded_pages_preserve_full_scalar_targets() {
        let mut docs = Documents::new(Path::new("project"));
        let contents = "🌊".repeat(300);
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: contents.clone(),
        });
        let labels = vec![contents; 129];
        let page = NavigationPage::read(doc.version(), &labels, 0, usize::MAX, |s| (s, [0, 300]));
        assert_eq!(page.next, Some(128));
        assert_eq!(page.rows.len(), 128);
        assert_eq!(page.rows[0].label.chars().count(), 257);
        assert_eq!(page.rows[0].anchor.resolve(doc), Some([0, 300]));
        let empty = NavigationPage::read(doc.version(), &labels, usize::MAX, 2, |s| (s, [0, 1]));
        assert!(empty.rows.is_empty() && empty.next.is_none());
    }
}
