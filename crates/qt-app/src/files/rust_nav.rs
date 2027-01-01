//! Explicit, project-local language queries. An asynchronous response never
//! navigates the editor. Opening a reviewed disk hit uses the normal file guard.
use super::*;
use qt_core::editor_lsp::{self as lsp, LspDocument, LspLocation};

#[derive(Default)]
pub(super) struct Navigation {
    index: Option<Arc<qt_runtime::qt_index::BackgroundService>>,
    pending: Option<Receiver<Result<Vec<Hit>, String>>>,
    origin: Option<Origin>,
    hits: Vec<Hit>,
    back: Vec<Place>,
    previous_view: Option<(egui::Id, egui::Rect)>,
    refocus: Option<(Revision, [usize; 2])>,
    pub(super) message: String,
}

impl Navigation {
    /// Lookup status and results share the column above the source. When
    /// they shorten it, preserve a visible caret without undoing a scroll.
    pub(super) fn shrinking_view(&mut self, id: egui::Id, view: egui::Rect) -> Option<egui::Rect> {
        let (previous_id, previous) = self.previous_view.replace((id, view))?;
        (self.origin.is_some()
            && id == previous_id
            && view.top() == previous.top()
            && view.bottom() < previous.bottom())
        .then_some(previous)
    }

    pub(super) fn clear_session(&mut self) {
        *self = Self {
            index: self.index.take(),
            ..Self::default()
        };
    }
}

#[derive(Clone)]
struct Place {
    path: PathBuf,
    revision: Revision,
    selection: [usize; 2],
}

#[derive(Clone)]
struct Origin {
    place: Place,
    buffers: BTreeMap<PathBuf, Revision>,
}

impl Origin {
    fn current(&self, files: &Files) -> bool {
        files
            .recovery
            .cursors
            .get(&self.place.path)
            .copied()
            .unwrap_or_default()
            == self.place.selection
            && files.selected.as_ref() == Some(&self.place.path)
            && self.buffers
                == files
                    .rust_buffers()
                    .map(|d| (d.path().to_owned(), d.revision()))
                    .collect()
    }
}

pub(super) struct Jump {
    origin: Origin,
    span: [usize; 2],
}

impl Jump {
    pub(super) fn current(&self, files: &Files) -> bool {
        self.origin.current(files)
    }
}

struct Hit {
    path: PathBuf,
    span: [usize; 2],
    label: String,
    digest: Option<String>,
}

fn rust(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "rs")
}

fn source(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e,
            "rs" | "c"
                | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "hpp"
                | "hh"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "mjs"
                | "cjs"
        )
    })
}

fn identifier(text: &str, caret: usize) -> Option<String> {
    let chars: Vec<_> = text.chars().collect();
    let valid = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = caret.min(chars.len());
    let mut end = start;
    while start > 0 && valid(chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && valid(chars[end]) {
        end += 1;
    }
    (start < end).then(|| chars[start..end].iter().collect())
}

/// Indexed call edges are approximate. Verify each hit against the indexed
/// file fingerprint and the actual identifier on its source line.
fn indexed(
    access: &EditorFiles,
    snapshots: &[LspDocument],
    service: &qt_runtime::qt_index::BackgroundService,
    symbol: &str,
    references: bool,
    started: std::time::SystemTime,
) -> Vec<Hit> {
    if service.project_root() != access.root() {
        return Vec::new();
    }
    let index = service.code_index();
    let fingerprints = service.fingerprints();
    let mut locations = Vec::new();
    let mut add = |file: &Path, line: usize| {
        if !source(file) || line == 0 || locations.len() >= 200 {
            return;
        }
        let absolute = access.root().join(file);
        let key = file.to_string_lossy().replace('\\', "/");
        if fingerprints
            .get(&key)
            .is_none_or(|fp| fp != &qt_runtime::qt_index::service::source_fingerprint(&absolute))
        {
            return;
        }
        let Ok(file_data) = access.load(file) else {
            return;
        };
        if snapshots
            .iter()
            .any(|doc| doc.path == file && doc.text != file_data.contents)
        {
            return;
        }
        let Some(text) = file_data.contents.lines().nth(line - 1) else {
            return;
        };
        let Some((at, _)) = text.match_indices(symbol).find(|(at, _)| {
            let before = text[..*at].chars().next_back();
            let after = text[*at + symbol.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        }) else {
            return;
        };
        let column = text[..at].encode_utf16().count() as u32;
        locations.push(LspLocation {
            path: absolute,
            range: lsp::LspRange {
                start: lsp::LspPosition {
                    line: (line - 1) as u32,
                    character: column,
                },
                end: lsp::LspPosition {
                    line: (line - 1) as u32,
                    character: column + symbol.encode_utf16().count() as u32,
                },
            },
        });
    };
    if references {
        for edge in &index.call_graph {
            if edge.callee.rsplit([':', '.']).next() == Some(symbol) {
                add(&edge.file, edge.line);
            }
        }
    } else {
        for f in &index.functions {
            if f.name == symbol {
                add(&f.file, f.line);
            }
        }
        for c in &index.classes {
            if c.name == symbol {
                add(&c.file, c.line);
            }
            for m in &c.methods {
                if m.name == symbol {
                    add(&m.file, m.line);
                }
            }
        }
    }
    resolve(access, snapshots, locations, started)
}

fn resolve(
    access: &EditorFiles,
    snapshots: &[LspDocument],
    locations: Vec<LspLocation>,
    started: std::time::SystemTime,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut disk = HashMap::new();
    let mut remaining = lsp::MAX_SNAPSHOT_BYTES;
    for location in locations {
        let Ok(path) = location.path.strip_prefix(access.root()) else {
            continue;
        };
        if !source(path)
            || !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        let (text, digest) = if let Some(doc) = snapshots.iter().find(|d| d.path == path) {
            (doc.text.as_str(), None)
        } else {
            let Some((text, digest)) = disk
                .entry(path.to_owned())
                .or_insert_with(|| {
                    if remaining == 0 {
                        return None;
                    }
                    let file = access.load(path).ok()?;
                    // Results for unopened files have no LSP document version.
                    // Reject writes during indexing and recheck the digest on click.
                    let modified = std::fs::metadata(access.root().join(path))
                        .ok()?
                        .modified()
                        .ok()?;
                    if modified >= started {
                        return None;
                    }
                    remaining = remaining.checked_sub(file.contents.len())?;
                    let digest = qt_novel::writer_profile::digest(&file.contents);
                    Some((file.contents, digest))
                })
                .as_ref()
            else {
                continue;
            };
            (text.as_str(), Some(digest.clone()))
        };
        let Some(span) = lsp::scalar_span(text, location.range) else {
            continue;
        };
        let pos = location.range.start;
        let line = text.split('\n').nth(pos.line as usize).unwrap_or_default();
        let snippet: String = line.trim().chars().take(100).collect();
        hits.push(Hit {
            path: path.to_owned(),
            span,
            digest,
            label: format!(
                "{}:{}:{}    {snippet}",
                path.display(),
                pos.line + 1,
                pos.character + 1
            ),
        });
    }
    hits
}

impl Files {
    pub(crate) fn bind_navigation_index(
        &mut self,
        index: Arc<qt_runtime::qt_index::BackgroundService>,
    ) {
        self.navigation.index = Some(index);
    }
    fn rust_buffers(&self) -> impl Iterator<Item = &Document> {
        self.documents.iter().filter(|d| source(d.path()))
    }

    fn lookup(&mut self, ctx: egui::Context, references: bool) {
        let (Some(access), Some(doc)) = (self.access.clone(), self.active()) else {
            return;
        };
        let path = doc.path().to_owned();
        let selection = self
            .recovery
            .cursors
            .get(&path)
            .copied()
            .unwrap_or_default();
        let place = Place {
            path: path.clone(),
            revision: doc.revision(),
            selection,
        };
        let mut snapshots = Vec::new();
        let mut buffers = BTreeMap::new();
        let mut bytes = 0;
        for d in self.documents.iter().filter(|d| source(d.path())) {
            bytes += d.text().len();
            if bytes > lsp::MAX_SNAPSHOT_BYTES || snapshots.len() >= lsp::MAX_SNAPSHOT_DOCUMENTS {
                self.navigation.message =
                    "Close some source tabs before looking up symbols.".into();
                return;
            }
            buffers.insert(d.path().to_owned(), d.revision());
            snapshots.push(LspDocument {
                path: d.path().to_owned(),
                text: d.text().to_owned(),
            });
        }
        let (tx, rx) = async_channel::bounded(1);
        self.navigation.origin = Some(Origin { place, buffers });
        self.navigation.pending = Some(rx);
        self.navigation.hits.clear();
        self.navigation.message = "Looking up symbol…".into();
        let index = self.navigation.index.clone();
        self.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let doc = snapshots
                    .iter()
                    .find(|s| s.path == path)
                    .ok_or_else(|| "Source unavailable".to_string())?;
                let pos = lsp::scalar_position(&doc.text, selection[1])
                    .ok_or_else(|| "Invalid cursor location".to_string())?;
                let started = std::time::SystemTime::now();
                let symbol = identifier(&doc.text, selection[1])
                    .ok_or_else(|| "Place the caret on a symbol.".to_string())?;
                if rust(&path) {
                    let rust_docs: Vec<_> = snapshots
                        .iter()
                        .filter(|d| rust(&d.path))
                        .cloned()
                        .collect();
                    let locations = if references {
                        lsp::rust_analyzer_references(access.root(), doc, pos, &rust_docs, true)
                    } else {
                        lsp::rust_analyzer_definition(access.root(), doc, pos, &rust_docs)
                    };
                    if let Ok(locations) = locations {
                        return Ok(resolve(&access, &snapshots, locations, started));
                    }
                }
                let index = index
                    .as_ref()
                    .ok_or_else(|| "Project index unavailable.".to_string())?;
                Ok(indexed(
                    &access, &snapshots, index, &symbol, references, started,
                ))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.try_send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn finish_jump(&mut self, jump: &Jump) {
        self.navigation.back.push(jump.origin.place.clone());
        self.navigation.origin = None;
        self.navigation.hits.clear();
        self.navigation.message.clear();
        self.restore_atlas_selection(jump.span);
        self.focus_editor = true;
    }

    pub(super) fn rust_navigation(&mut self, ui: &mut egui::Ui) {
        // A pointer click outside TextEdit can consume focus for the rest
        // of its frame. Restore the exact target on the next pass.
        if let Some((revision, span)) = self.navigation.refocus.take()
            && self.active().is_some_and(|d| d.revision() == revision)
        {
            self.restore_atlas_selection(span);
        }
        let Some(doc) = self
            .active()
            .filter(|d| source(d.path()) && self.access.is_some())
        else {
            return;
        };
        let id = egui::Id::new(("document", doc.id(), doc.session()));
        let mut lookup = None;
        let busy = self.navigation.pending.is_some();
        if !busy && ui.memory(|m| m.has_focus(id)) {
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::SHIFT, egui::Key::F12) {
                    lookup = Some(true)
                } else if input.consume_key(egui::Modifiers::NONE, egui::Key::F12) {
                    lookup = Some(false)
                }
            });
        }
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            for (label, refs, key) in [
                ("Definition", false, "F12"),
                ("References", true, "Shift+F12"),
            ] {
                if ui
                    .add_enabled(!busy, egui::Button::new(label))
                    .on_hover_text(format!("{key} · Look up the symbol in this project"))
                    .clicked()
                {
                    lookup = Some(refs)
                }
            }
            if !self.navigation.back.is_empty() {
                back = ui
                    .button("Back")
                    .on_hover_text("Ctrl/Cmd+Alt+Left")
                    .clicked()
                    || ui.input_mut(|i| {
                        i.consume_key(
                            egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                            egui::Key::ArrowLeft,
                        )
                    });
            }
            if !busy
                && (!self.navigation.message.is_empty() || !self.navigation.hits.is_empty())
                && ui.button("Dismiss").clicked()
            {
                self.navigation.origin = None;
                self.navigation.hits.clear();
                self.navigation.message.clear();
            }
        });
        if back && let Some(place) = self.navigation.back.pop() {
            if self
                .documents
                .get(&place.path)
                .is_some_and(|d| d.revision() == place.revision)
            {
                self.reveal_open_range(&place.path, place.selection);
                self.navigation.refocus = Some((place.revision, place.selection));
                ui.ctx().request_repaint();
            } else {
                self.navigation.message = "Previous source changed or closed.".into();
            }
        }
        if let Some(references) = lookup {
            self.lookup(ui.ctx().clone(), references)
        }
        if let Some(rx) = &self.navigation.pending
            && let Ok(result) = rx.try_recv()
        {
            self.navigation.pending = None;
            if self.navigation.origin.is_none() {
                self.navigation.message = "Source or cursor changed. Repeat the lookup.".into();
                return;
            }
            self.navigation.message = match result {
                Ok(hits) if hits.is_empty() => {
                    "No project locations. Use Find for literal matches.".into()
                }
                Ok(hits) => {
                    self.navigation.hits = hits;
                    String::new()
                }
                Err(error) => error,
            };
        }
        if self
            .navigation
            .origin
            .as_ref()
            .is_some_and(|o| !o.current(self))
        {
            self.navigation.origin = None;
            self.navigation.hits.clear();
            self.navigation.message = "Source or cursor changed. Repeat the lookup.".into();
        }
        if !self.navigation.message.is_empty() {
            ui.small(&self.navigation.message);
        }
        if self.navigation.hits.is_empty() {
            return;
        }
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("rust-results")
            .max_height(115.)
            .show(ui, |ui| {
                for (i, hit) in self.navigation.hits.iter().enumerate() {
                    if ui
                        .add(egui::Button::selectable(false, &hit.label).truncate())
                        .clicked()
                    {
                        chosen = Some(i)
                    }
                }
            });
        if let Some(i) = chosen
            && let Some(origin) = self.navigation.origin.clone()
        {
            let hit = &self.navigation.hits[i];
            let jump = Jump {
                origin,
                span: hit.span,
            };
            if let Some(digest) = &hit.digest {
                self.load_target(hit.path.clone(), Some(digest.clone()), Some(jump), None);
            } else {
                self.revisit(&hit.path.clone());
                self.finish_jump(&jump);
                self.navigation.refocus = self.active().map(|d| (d.revision(), jump.span));
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp::{LspPosition, LspRange};
    use std::time::SystemTime;

    #[test]
    fn identifier_uses_scalar_carets_and_stops_at_punctuation() {
        assert_eq!(identifier("雪 foo_bar(x)", 7).as_deref(), Some("foo_bar"));
        assert_eq!(identifier("雪 foo_bar(x)", 1).as_deref(), Some("雪"));
        assert_eq!(identifier("  ()", 2), None);
    }

    #[test]
    fn typescript_hits_reject_stale_disk_locations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let access = EditorFiles::open(&root).unwrap();
        let path = access.root().join("source.ts");
        std::fs::write(&path, "function greet() {}").unwrap();
        let location = || LspLocation {
            path: path.clone(),
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 9,
                },
                end: LspPosition {
                    line: 0,
                    character: 14,
                },
            },
        };
        assert!(resolve(&access, &[], vec![location()], SystemTime::UNIX_EPOCH).is_empty());
        let hits = resolve(
            &access,
            &[],
            vec![location()],
            SystemTime::now() + Duration::from_secs(5),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].span, [9, 14]);
    }

    #[test]
    fn disk_hits_require_a_stable_project_source_and_drafts_take_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let access = EditorFiles::open(&root).unwrap();
        let disk = access.root().join("lib.rs");
        let outside = access.root().parent().unwrap().join("external.rs");
        for path in [&disk, &outside] {
            std::fs::write(path, "fn old() {}").unwrap();
        }
        let hit = |path| LspLocation {
            path,
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 3,
                },
                end: LspPosition {
                    line: 0,
                    character: 6,
                },
            },
        };
        let later = SystemTime::now() + Duration::from_secs(5);
        let results = resolve(&access, &[], vec![hit(outside), hit(disk.clone())], later);
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].digest,
            Some(qt_novel::writer_profile::digest("fn old() {}"))
        );
        assert!(
            resolve(
                &access,
                &[],
                vec![hit(disk.clone())],
                SystemTime::UNIX_EPOCH
            )
            .is_empty()
        );
        let draft = LspDocument {
            path: "lib.rs".into(),
            text: "fn new() {}".into(),
        };
        let results = resolve(&access, &[draft], vec![hit(disk)], SystemTime::UNIX_EPOCH);
        assert!(results[0].label.contains("fn new"));
        assert!(results[0].digest.is_none());
    }
}
