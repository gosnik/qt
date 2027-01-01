//! The editor remains the only owner of mutable text. Workers return style
//! ranges only, and only one parser may be in flight per project editor.
use super::*;
use egui::{Color32, TextFormat, text::LayoutJob};
use qt_runtime::qt_index::{
    grammar::Grammar,
    highlight::{self, Role, Span},
    scan::classify_file,
};

#[derive(Default)]
pub(super) struct Syntax {
    pending: Option<Receiver<Parsed>>,
    // Most recently displayed first. Only paged results retain a source snapshot.
    ready: Vec<Parsed>,
}

struct Parsed {
    revision: Revision,
    valid: std::sync::Weak<()>,
    spans: Vec<Span>,
    window: Option<(usize, Arc<highlight::Snapshot>)>,
}

impl Syntax {
    fn select(&mut self, revision: Revision) -> bool {
        self.ready.retain(|item| item.valid.strong_count() != 0);
        if let Some(index) = self.ready.iter().position(|item| item.revision == revision) {
            self.ready.swap(0, index);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(parsed) => {
                    self.pending = None;
                    if parsed.valid.strong_count() != 0 {
                        // A result for a parked tab must not evict the visible tab.
                        self.ready.retain(|item| item.revision != parsed.revision);
                        let parked = parsed.revision != revision && !self.ready.is_empty();
                        self.ready.truncate(1);
                        self.ready.insert(usize::from(parked), parsed);
                    }
                }
                Err(async_channel::TryRecvError::Closed) => self.pending = None,
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
        self.ready
            .first()
            .is_some_and(|item| item.revision == revision)
    }

    pub(super) fn prepare(
        &mut self,
        ui: &egui::Ui,
        engine: &qt_core::Engine,
        doc: &Document,
        page: Option<usize>,
    ) -> &[Span] {
        let revision = doc.revision();
        let mut snapshot = None;
        if self.select(revision) {
            let parsed = &self.ready[0];
            match (&parsed.window, page) {
                (Some((cached, tree)), Some(request)) if *cached != request => {
                    snapshot = Some(Arc::clone(tree));
                }
                _ => return &parsed.spans,
            }
        }
        // Keep the overlapping fringe coloured during a page change. select()
        // already discarded invalid revisions, including same-length edits.
        let fringe = self
            .ready
            .first()
            .filter(|entry| entry.revision == revision)
            .map_or(&[][..], |entry| entry.spans.as_slice());
        if self.pending.is_some() {
            return fringe;
        }
        if doc.text().is_empty() || (page.is_none() && doc.text().len() > highlight::MAX_BYTES) {
            return &[];
        }
        let Some(grammar) = Grammar::for_file(classify_file(doc.path()), doc.path()) else {
            return &[];
        };
        let valid = doc.revision_marker();
        let source = if snapshot.is_some() {
            String::new()
        } else {
            doc.text().to_owned()
        };
        let ctx = ui.ctx().clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        #[cfg(feature = "editor-load-probe")]
        if std::env::var_os("QT_EDITOR_TIMINGS").is_some() {
            if let Some(page) = page {
                eprintln!("qt syntax page {page} cached {}", snapshot.is_some());
            } else {
                eprintln!("qt syntax parse requested");
            }
        }
        engine.runtime_handle().spawn_blocking(move || {
            let cancelled = || valid.strong_count() == 0 || tx.is_closed();
            let (window, spans) = if let Some(page) = page {
                let tree = snapshot.or_else(|| {
                    highlight::Snapshot::parse(grammar, source, cancelled).map(Arc::new)
                });
                let spans = tree.as_ref().and_then(|tree| tree.page(page, cancelled));
                #[cfg(feature = "editor-load-probe")]
                if std::env::var_os("QT_EDITOR_TIMINGS").is_some() {
                    eprintln!(
                        "qt syntax page {page} spans {}",
                        spans.as_ref().map_or(0, Vec::len)
                    );
                }
                (tree.map(|tree| (page, tree)), spans)
            } else {
                (None, highlight::spans(grammar, &source, cancelled))
            };
            if tx
                .try_send(Parsed {
                    revision,
                    valid,
                    spans: spans.unwrap_or_default(),
                    window,
                })
                .is_ok()
            {
                ctx.request_repaint();
            }
        });
        fringe
    }
}

fn ink(role: Role, dark: bool) -> Color32 {
    let (night, day) = match role {
        Role::Keyword => ([223, 173, 247], [117, 46, 150]),
        Role::Function => ([150, 231, 205], [14, 102, 79]),
        Role::Comment => ([157, 178, 176], [78, 101, 96]),
        Role::Number | Role::Constant => ([255, 185, 149], [154, 62, 25]),
        Role::String => ([236, 209, 148], [118, 79, 15]),
        Role::Type => ([143, 206, 246], [24, 88, 146]),
    };
    let [r, g, b] = if dark { night } else { day };
    Color32::from_rgb(r, g, b)
}

// TextEdit may lay out again after mutating the buffer in this very
// frame. Never slice changed UTF-8 text with the preceding byte offsets.
pub(super) fn layouter(
    valid: std::sync::Weak<()>,
    spans: &[Span],
) -> impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> + '_ {
    move |ui, text, width| {
        layout(
            ui,
            text.as_str(),
            width,
            if valid.strong_count() == 0 {
                &[]
            } else {
                spans
            },
        )
    }
}

pub(super) fn layout(ui: &egui::Ui, text: &str, width: f32, spans: &[Span]) -> Arc<egui::Galley> {
    let job = layout_job(ui, text, width, spans);
    ui.fonts_mut(|f| f.layout_job(job))
}

pub(super) fn layout_job(ui: &egui::Ui, text: &str, width: f32, spans: &[Span]) -> LayoutJob {
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let line_height =
        ui.fonts_mut(|f| f.row_height(&font_id)) + ui.spacing().extra_text_line_spacing;
    let normal = TextFormat {
        font_id,
        line_height: Some(line_height),
        color: ui.visuals().widgets.inactive.text_color(),
        ..Default::default()
    };
    let mut job = LayoutJob {
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    job.wrap.max_width = width;
    job.text.reserve(text.len());
    let mut start = 0;
    for (range, role) in spans {
        if start < range.start {
            job.append(&text[start..range.start], 0., normal.clone());
        }
        job.append(
            &text[range.clone()],
            0.,
            TextFormat {
                color: ink(*role, ui.visuals().dark_mode),
                ..normal.clone()
            },
        );
        start = range.end;
    }
    if start < text.len() || text.is_empty() {
        job.append(&text[start..], 0., normal);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, ImeEvent, RawInput};

    #[test]
    fn tab_return_during_parse_and_stale_completion_preserve_live_styles() {
        let mut docs = Documents::new(Path::new("source"));
        let mut cache = Syntax::default();
        let mut open = |name: &str| {
            let doc = docs.open(EditorFile {
                path: name.into(),
                contents: format!("fn {}() {{}}", name.trim_end_matches(".rs")),
            });
            Parsed {
                revision: doc.revision(),
                valid: doc.revision_marker(),
                window: None,
                spans: highlight::spans(Grammar::Rust, doc.text(), || false).unwrap(),
            }
        };
        let a = open("first.rs");
        let b = open("second.rs");
        let c = open("third.rs");
        let (first, second, third) = (a.revision, b.revision, c.revision);
        let expected = a.spans.clone();
        cache.ready = vec![b, a];
        let (tx, rx) = async_channel::bounded(1);
        cache.pending = Some(rx);
        assert!(cache.select(first));
        assert_eq!(cache.ready[0].spans, expected);
        assert!(cache.pending.is_some());
        tx.try_send(c).unwrap();
        assert!(cache.select(first));
        assert!(cache.select(third));
        assert!(!cache.select(second));
        assert!(cache.select(first));

        let doc = docs.get_mut(Path::new("second.rs")).unwrap();
        let (tx, rx) = async_channel::bounded(1);
        cache.pending = Some(rx);
        tx.try_send(Parsed {
            revision: second,
            window: None,
            valid: doc.revision_marker(),
            spans: highlight::spans(Grammar::Rust, doc.text(), || false).unwrap(),
        })
        .unwrap();
        doc.edit(second, |s| *s = "🌊".into()).unwrap();
        assert!(!cache.select(doc.revision()));
        assert!(cache.select(third));
        assert!(cache.select(first));
        assert!(docs.close(Path::new("first.rs")));
        assert!(!cache.select(first));
        assert!(cache.select(third));
    }

    #[test]
    fn late_page_after_same_length_edit_is_discarded() {
        let mut docs = Documents::new(Path::new("source"));
        let doc = docs.open(EditorFile {
            path: "late.rs".into(),
            contents: "// test\n".repeat(40_000),
        });
        let revision = doc.revision();
        let valid = doc.revision_marker();
        let tree =
            highlight::Snapshot::parse(Grammar::Rust, doc.text().to_owned(), || false).unwrap();
        let spans = tree.page(4, || false).unwrap();
        assert!(!spans.is_empty());
        doc.edit(revision, |s| s.replace_range(270_003..270_007, "🌊"))
            .unwrap();
        let (tx, rx) = async_channel::bounded(1);
        let mut cache = Syntax {
            pending: Some(rx),
            ..Default::default()
        };
        tx.try_send(Parsed {
            revision,
            valid,
            spans,
            window: Some((4, Arc::new(tree))),
        })
        .unwrap();
        assert!(!cache.select(doc.revision()));
        assert!(cache.ready.is_empty());
    }

    #[test]
    fn ime_replaces_a_highlighted_selection_without_reusing_invalid_ranges() {
        let ctx = egui::Context::default();
        let mut docs = Documents::new(Path::new("source"));
        let original = "pub fn sample() {}";
        let doc = docs.open(EditorFile {
            path: "lib.rs".into(),
            contents: original.into(),
        });
        let id = egui::Id::new("source-ime");
        let frame = |doc: &mut Document, events| {
            ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let spans = highlight::spans(Grammar::Rust, doc.text(), || false).unwrap();
                    let layout = layouter(doc.revision_marker(), &spans);
                    let mut buffer = EditorBuffer::new(doc);
                    let output =
                        document_field(ui, id, &mut buffer, layout, |field| field.code_editor());
                    output.response.response.request_focus();
                    assert_eq!(output.galley.text(), doc.text());
                },
            )
            .drop_without_applying_deltas();
        };
        frame(doc, vec![]);
        let mut state = egui::TextEdit::load_state(&ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(original.len()),
            )));
        state.store(&ctx, id);
        frame(
            doc,
            vec![Event::Ime(ImeEvent::Preedit {
                text: "ni".into(),
                active_range_chars: None,
            })],
        );
        assert_eq!(doc.text(), original);
        frame(doc, vec![Event::Ime(ImeEvent::Commit("你".into()))]);
        assert_eq!(doc.text(), "你");
    }
}
