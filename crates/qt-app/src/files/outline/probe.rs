//! Experimental parser state lives only while this Outline follows one draft.
use super::*;
use qt_novel::outline::incremental::{Edit, Index};

// Cloning a request shares the last published tree. Only workers copy the
// source bytes and apply edits, so superseded requests cannot consume the base.
#[derive(Clone)]
pub(in crate::files) struct History {
    index: Option<Arc<Index>>,
    pub(super) at: Revision,
    edits: Vec<Edit>,
    inserted: usize,
}

impl History {
    pub(super) fn new(index: Arc<Index>, at: Revision) -> Self {
        Self {
            index: Some(index),
            at,
            edits: Vec::new(),
            inserted: 0,
        }
    }

    pub(in crate::files) fn record(
        &mut self,
        before: Revision,
        after: Revision,
        removed: std::ops::Range<usize>,
        inserted: &str,
    ) {
        if self.index.is_none() || before == after {
            return;
        }
        if self.at != before || self.edits.len() >= 64 || inserted.len() > 65536 - self.inserted {
            self.index = None;
            self.edits.clear();
            return;
        }
        self.inserted += inserted.len();
        self.edits.push(Edit {
            removed,
            inserted: inserted.to_owned(),
        });
        self.at = after;
    }
}

pub(super) fn parse(text: String, prior: Option<History>) -> Result<Response, String> {
    let (index, edits) = prior
        .map(|h| (h.index.map(Arc::unwrap_or_clone), h.edits))
        .unwrap_or_default();
    let start = Instant::now();
    let Ok((index, update)) = Index::parse(index, text.clone(), &edits) else {
        return Ok(Response::Rows(headings(&text)?));
    };
    if std::env::var_os("QT_OUTLINE_TIMINGS").is_some() {
        eprintln!(
            "outline reused={} fallback={} edits={} rows={} us={}",
            update.reused,
            update.fallback,
            edits.len(),
            update.headings.len(),
            start.elapsed().as_micros()
        );
    }
    Ok(Response::Indexed(update.headings, Arc::new(index)))
}

#[test]
fn editor_chain_uses_utf8_offsets_and_discards_unobserved_changes() {
    use egui::{TextBuffer, text::CharIndex};
    let mut docs = Documents::new(Path::new("test"));
    let doc = docs.open(EditorFile {
        path: "draft.md".into(),
        contents: "🌊\n\n## One\n".into(),
    });
    let (index, _) = Index::parse(None, doc.text().into(), &[]).unwrap();
    let mut history = History::new(Arc::new(index), doc.revision());
    {
        let mut buffer = EditorBuffer(doc, Some(&mut history));
        buffer.delete_char_range(CharIndex(6)..CharIndex(9));
        buffer.insert_text("Two", CharIndex(6));
    }
    assert_eq!(history.at, doc.revision());
    assert_eq!(history.edits[0].removed, 9..12);
    let (index, update) = Index::parse(
        history.index.map(Arc::unwrap_or_clone),
        doc.text().into(),
        &history.edits,
    )
    .unwrap();
    assert!(update.reused);
    assert_eq!(update.headings, headings("🌊\n\n## Two\n").unwrap());
    let mut history = History::new(Arc::new(index), doc.revision());
    doc.edit(doc.revision(), |text| text.push('!')).unwrap();
    EditorBuffer(doc, Some(&mut history)).insert_text("é", CharIndex(0));
    assert!(history.index.is_none());
}
