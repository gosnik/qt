//! Editor navigation uses the project index for discovery and rust-analyzer
//! for semantic requests in Rust buffers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Position;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::*;

use qt_core::editor_lsp::{
    LspDocument, LspPosition, MAX_SNAPSHOT_BYTES, MAX_SNAPSHOT_DOCUMENTS, rust_analyzer_definition,
    rust_analyzer_references,
};
use qt_runtime::qt_index::{BackgroundService, tools::plain_fts_query};

use super::super::{EditorNavigateBack, FindReferences, GoToDefinition, GoToProjectSymbol};
use super::{
    EditorFiles, PickerItem, Review, View, Workspace, editor_error, editor_language, open_picker,
};
use crate::workspace::dock::Pane;

const MAX_HISTORY: usize = 100;
const MAX_OCCURRENCES: usize = 200;
type EditorVersions = Vec<(EntityId, u64)>;

#[derive(Default)]
pub(in crate::workspace) struct Navigation {
    back: Vec<BackTarget>,
    busy: bool,
}

enum BackTarget {
    File(Location),
    Review(Review),
}

impl Navigation {
    pub(super) fn clear_thread_reviews(&mut self) {
        self.back
            .retain(|target| !matches!(target, BackTarget::Review(Review::Thread(_))));
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Location {
    path: PathBuf,
    position: Position,
}

struct Hit {
    location: Location,
    label: String,
    detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Definition,
    References,
    IndexedCallers,
}

impl Lookup {
    fn name(self) -> &'static str {
        match self {
            Self::Definition => "Go to Definition",
            Self::References => "Find References",
            Self::IndexedCallers => "Find Indexed Callers",
        }
    }
}

struct LookupRequest {
    kind: Lookup,
    name: String,
    position: LspPosition,
    document: LspDocument,
    open_documents: Vec<LspDocument>,
}

impl Workspace {
    pub(in crate::workspace) fn go_to_project_symbol(
        &mut self,
        _: &GoToProjectSymbol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine.is_ssh_project() {
            window.push_notification(
                Notification::info("Project symbols are unavailable for SSH projects."),
                cx,
            );
            return;
        }
        if self.editor.navigation.busy {
            return;
        }
        let service = self.runtime.index_service().clone();
        self.start_navigation(cx);
        self.editor_job(
            move |_| Ok(indexed_symbols(&service, None)),
            move |this, result, window, cx| {
                if !this.finish_navigation(cx) {
                    return;
                }
                match result {
                    Ok(hits) => {
                        this.show_navigation_picker("Go to Project Symbol", hits, None, window, cx)
                    }
                    Err(err) => editor_error("Could not load project symbols", &err, window, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn go_to_definition(
        &mut self,
        _: &GoToDefinition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lookup_at_caret(Lookup::Definition, window, cx);
    }

    pub(in crate::workspace) fn find_references(
        &mut self,
        _: &FindReferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lookup_at_caret(Lookup::References, window, cx);
    }

    fn lookup_at_caret(&mut self, lookup: Lookup, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.navigation.busy {
            return;
        }
        let current = self
            .editor
            .current()
            .filter(|_| self.editor.view != View::Thread && self.editor.review.is_none());
        let Some(current) = current else {
            window.push_notification(
                Notification::info("Open a source file and place the caret on a symbol."),
                cx,
            );
            return;
        };
        let input = current.input.read(cx);
        let other_buffers = self
            .editor
            .tabs
            .iter()
            .filter(|doc| doc.path != current.path && doc.dirty)
            .collect::<Vec<_>>();
        let snapshot_bytes = other_buffers.iter().fold(input.text().len(), |bytes, doc| {
            bytes.saturating_add(doc.input.read(cx).text().len())
        });
        if snapshot_bytes > MAX_SNAPSHOT_BYTES || other_buffers.len() >= MAX_SNAPSHOT_DOCUMENTS {
            window.push_notification(
                Notification::warning("Too many unsaved edits for a symbol lookup. Save or close some of the open files."),
                cx,
            );
            return;
        }
        let text = input.value().to_string();
        let offset = input.cursor();
        let Some(name) = identifier_at(&text, offset).map(str::to_owned) else {
            window.push_notification(Notification::info("Place the caret on a symbol first."), cx);
            return;
        };
        let origin = Location {
            path: current.path.clone(),
            position: input.cursor_position(),
        };
        let source_input = current.input.clone();
        let versions = self.editor_versions();
        let position = utf16_position(&text, offset);
        let root = self.cwd().to_path_buf();
        let document = LspDocument {
            path: root.join(&origin.path),
            text,
        };
        let open_documents = other_buffers
            .into_iter()
            .map(|doc| LspDocument {
                path: root.join(&doc.path),
                text: doc.input.read(cx).value().to_string(),
            })
            .collect::<Vec<_>>();
        let service = self.runtime.index_service().clone();
        self.start_navigation(cx);
        let request = LookupRequest {
            kind: lookup,
            name,
            position,
            document,
            open_documents,
        };
        self.editor_job(
            move |root| Ok(lookup_symbol(&root, &service, request)),
            move |this, result, window, cx| {
                if !this.finish_navigation(cx)
                    || this.editor.view == View::Thread
                    || this.editor.review.is_some()
                    || !this
                        .editor
                        .current()
                        .is_some_and(|doc| doc.input == source_input)
                    || source_input.read(cx).cursor_position() != origin.position
                {
                    return;
                }
                if this.editor_versions() != versions {
                    this.navigation_stale(window, cx);
                    return;
                }
                match result {
                    Ok((title, mut hits)) if lookup == Lookup::Definition && hits.len() == 1 => {
                        if !title.starts_with("Rust definition") {
                            window.push_notification(
                                Notification::info("Opened an indexed definition candidate."),
                                cx,
                            );
                        }
                        this.jump_to(hits.remove(0).location, window, cx);
                    }
                    Ok((title, hits)) => {
                        this.show_navigation_picker(&title, hits, Some(versions), window, cx)
                    }
                    Err(err) => editor_error(lookup.name(), &err, window, cx),
                }
            },
            window,
            cx,
        );
    }

    fn start_navigation(&mut self, cx: &mut Context<Self>) {
        self.editor.navigation.busy = true;
        cx.notify();
    }

    fn finish_navigation(&mut self, cx: &mut Context<Self>) -> bool {
        self.editor.navigation.busy = false;
        cx.notify();
        self.shown
    }

    fn editor_versions(&self) -> EditorVersions {
        self.editor
            .tabs
            .iter()
            .map(|doc| (doc.input.entity_id(), doc.revision))
            .collect()
    }

    fn navigation_stale(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(
            Notification::info("An open file changed. Run the symbol lookup again."),
            cx,
        );
    }

    fn show_navigation_picker(
        &mut self,
        title: &str,
        hits: Vec<Hit>,
        versions: Option<EditorVersions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if hits.is_empty() {
            window.push_notification(Notification::info(format!("{title} · No results")), cx);
            return;
        }
        let weak = cx.entity().downgrade();
        let items = hits
            .iter()
            .enumerate()
            .map(|(index, hit)| PickerItem::new(index.to_string(), &hit.label).detail(&hit.detail))
            .collect();
        let picker = open_picker(
            title.to_string(),
            "Filter results",
            items,
            None,
            move |item, window, cx| {
                let Some(hit) = item
                    .value
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| hits.get(index))
                else {
                    return;
                };
                let _ = weak.update(cx, |this, cx| {
                    if this.shown {
                        if versions
                            .as_ref()
                            .is_some_and(|versions| versions != &this.editor_versions())
                        {
                            this.navigation_stale(window, cx);
                            return;
                        }
                        this.jump_to(hit.location.clone(), window, cx);
                    }
                });
            },
            window,
            cx,
        );
        picker.update(cx, |picker, cx| picker.limit_results(150, cx));
    }

    fn jump_to(&mut self, destination: Location, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_navigation_origin(Some(&destination), cx);
        self.open_editor_position(destination.path, Some(destination.position), window, cx);
    }

    fn push_navigation_origin(&mut self, origin: BackTarget) {
        let history = &mut self.editor.navigation.back;
        if history.len() == MAX_HISTORY {
            history.remove(0);
        }
        history.push(origin);
    }

    pub(super) fn remember_link_origin(&mut self, cx: &App) {
        self.remember_navigation_origin(None, cx);
    }

    fn remember_navigation_origin(&mut self, destination: Option<&Location>, cx: &App) {
        if self.editor.view == View::Thread {
            return;
        }
        if let Some(review) = self.editor.review.clone() {
            self.push_navigation_origin(BackTarget::Review(review));
        } else if let Some(doc) = self.editor.current() {
            let origin = Location {
                path: doc.path.clone(),
                position: doc.input.read(cx).cursor_position(),
            };
            let duplicate = matches!(self.editor.navigation.back.last(), Some(BackTarget::File(last)) if last == &origin);
            if destination != Some(&origin) && !duplicate {
                self.push_navigation_origin(BackTarget::File(origin));
            }
        }
    }

    pub(in crate::workspace) fn editor_navigate_back(
        &mut self,
        _: &EditorNavigateBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.editor.navigation.back.pop() {
            Some(BackTarget::File(location)) => {
                self.open_editor_position(location.path, Some(location.position), window, cx);
            }
            Some(BackTarget::Review(review)) => {
                self.editor.review = Some(review);
                self.set_project_view(View::Split, window, cx);
                self.project_dock.show(Pane::Editor, window, cx);
            }
            None => {}
        }
    }

    pub(super) fn render_editor_navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let has_source = self.editor.current().is_some() && self.editor.review.is_none();
        let can_go_back = !self.editor.navigation.back.is_empty();
        Button::new("editor-navigation")
            .label(if self.editor.navigation.busy {
                "Looking up…"
            } else {
                "Navigate"
            })
            .small()
            .ghost()
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                let symbol = weak.clone();
                let definition = weak.clone();
                let references = weak.clone();
                let callers = weak.clone();
                let back = weak.clone();
                menu.item(PopupMenuItem::new("Go to Project Symbol").on_click(
                    move |_, window, cx| {
                        let _ = symbol.update(cx, |this, cx| {
                            this.go_to_project_symbol(&GoToProjectSymbol, window, cx)
                        });
                    },
                ))
                .item(
                    PopupMenuItem::new("Go to Definition · F12")
                        .disabled(!has_source)
                        .on_click(move |_, window, cx| {
                            let _ = definition.update(cx, |this, cx| {
                                this.go_to_definition(&GoToDefinition, window, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Find References · Shift+F12")
                        .disabled(!has_source)
                        .on_click(move |_, window, cx| {
                            let _ = references.update(cx, |this, cx| {
                                this.find_references(&FindReferences, window, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Find Indexed Callers")
                        .disabled(!has_source)
                        .on_click(move |_, window, cx| {
                            let _ = callers.update(cx, |this, cx| {
                                this.lookup_at_caret(Lookup::IndexedCallers, window, cx)
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new("Navigate Back")
                        .disabled(!can_go_back)
                        .on_click(move |_, window, cx| {
                            let _ = back.update(cx, |this, cx| {
                                this.editor_navigate_back(&EditorNavigateBack, window, cx)
                            });
                        }),
                )
            })
    }
}

fn indexed_symbols(service: &BackgroundService, exact: Option<&str>) -> Vec<Hit> {
    let index = service.code_index();
    let classes = index.classes.iter().map(|item| {
        (
            &item.name,
            &item.qualified_name,
            &item.file,
            item.line,
            &item.kind,
        )
    });
    let functions = index.functions.iter().map(|item| {
        (
            &item.name,
            &item.qualified_name,
            &item.file,
            item.line,
            &item.kind,
        )
    });
    let mut hits = classes
        .chain(functions)
        .filter(|(name, _, _, _, _)| exact.is_none_or(|exact| name.as_str() == exact))
        .filter_map(|(name, qualified, path, line, kind)| {
            let line = u32::try_from(line).ok()?.saturating_sub(1);
            let label = if qualified.is_empty() {
                name
            } else {
                qualified
            };
            Some(Hit::new(
                path.clone(),
                Position::new(line, 0),
                label.clone(),
                kind,
            ))
        })
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| a.label.cmp(&b.label).then(a.detail.cmp(&b.detail)));
    hits.dedup_by(|a, b| a.location == b.location && a.label == b.label);
    hits
}

fn lookup_symbol(
    root: &Path,
    service: &BackgroundService,
    request: LookupRequest,
) -> (String, Vec<Hit>) {
    let LookupRequest {
        kind: lookup,
        name,
        position,
        document,
        open_documents,
    } = request;
    if lookup == Lookup::IndexedCallers {
        return (
            format!("Approximate indexed callers · {name}"),
            indexed_callers(service, &name),
        );
    }
    let use_rust = editor_language(&document.path) == "rust";
    let mut buffers = open_documents
        .iter()
        .chain(std::iter::once(&document))
        .filter_map(|doc| {
            Some((
                doc.path.strip_prefix(root).ok()?.to_path_buf(),
                doc.text.as_str(),
            ))
        })
        .collect::<HashMap<_, _>>();
    if use_rust {
        let result = if lookup == Lookup::Definition {
            rust_analyzer_definition(root, &document, position, &open_documents)
        } else {
            rust_analyzer_references(root, &document, position, &open_documents, false)
        };
        if let Ok(mut results) = result {
            results.sort_by(|a, b| {
                a.path.cmp(&b.path).then(
                    (a.range.start.line, a.range.start.character)
                        .cmp(&(b.range.start.line, b.range.start.character)),
                )
            });
            let files = EditorFiles::open(root).ok();
            let mut hits = Vec::new();
            let mut last_path = PathBuf::new();
            let mut disk = None;
            for location in results {
                let path = location.path.strip_prefix(root).unwrap_or(&location.path);
                if path.is_absolute() {
                    continue;
                }
                let line = location.range.start.line;
                if path != last_path {
                    last_path = path.to_path_buf();
                    disk = if buffers.contains_key(path) {
                        None
                    } else {
                        files
                            .as_ref()
                            .and_then(|files| files.load(path).ok())
                            .map(|file| file.contents)
                    };
                }
                let content = buffers.get(path).copied().or(disk.as_deref());
                let snippet = content.and_then(|text| text.lines().nth(line as usize));
                let column = snippet
                    .map(|text| character_column(text, location.range.start.character))
                    .unwrap_or(0);
                let label = snippet
                    .map(preview)
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| name.clone());
                hits.push(Hit::new(
                    path.to_path_buf(),
                    Position::new(line, column),
                    label,
                    "rust-analyzer",
                ));
            }
            return (
                format!(
                    "Rust {} · {name}",
                    if lookup == Lookup::Definition {
                        "definition"
                    } else {
                        "references"
                    }
                ),
                hits,
            );
        }
    }

    let fallback = if use_rust {
        " · rust-analyzer unavailable"
    } else {
        ""
    };
    if lookup == Lookup::Definition {
        return (
            format!("Indexed definitions · {name}{fallback}"),
            indexed_symbols(service, Some(&name)),
        );
    }
    let hits = occurrences(root, service, &name, &mut buffers);
    (format!("Text occurrences · {name}{fallback}"), hits)
}

fn indexed_callers(service: &BackgroundService, name: &str) -> Vec<Hit> {
    let index = service.code_index();
    let mut seen = HashSet::new();
    index
        .call_graph
        .iter()
        .filter(|edge| edge.callee.rsplit("::").next() == Some(name))
        .filter(|edge| seen.insert((&edge.file, edge.line, &edge.caller)))
        .take(MAX_OCCURRENCES)
        .map(|edge| {
            Hit::new(
                edge.file.clone(),
                Position::new((edge.line as u32).saturating_sub(1), 0),
                edge.caller.clone(),
                "Approximate caller",
            )
        })
        .collect()
}

fn occurrences(
    root: &Path,
    service: &BackgroundService,
    name: &str,
    buffers: &mut HashMap<PathBuf, &str>,
) -> Vec<Hit> {
    let mut open_paths = buffers.keys().cloned().collect::<Vec<_>>();
    open_paths.sort();
    let candidates = qt_runtime::qt_index::store::fts_search(
        &service.status().sqlite_database,
        root,
        &plain_fts_query(name),
        150,
    )
    .ok();
    let indexed = candidates
        .as_ref()
        .and_then(|value| value["matches"].as_array());
    let paths = indexed
        .into_iter()
        .flatten()
        .filter_map(|hit| hit["path"].as_str().map(PathBuf::from));
    let scan = service.project_scan();
    let fallback = scan
        .files
        .iter()
        .filter(|file| file.kind.is_searchable())
        .take(150)
        .map(|file| file.path.clone());
    let mut seen = HashSet::new();
    let files = EditorFiles::open(root).ok();
    let mut hits = Vec::new();
    for path in open_paths.into_iter().chain(paths).chain(fallback) {
        if !seen.insert(path.clone()) {
            continue;
        }
        let disk;
        let text = if let Some(text) = buffers.remove(&path) {
            text
        } else {
            let Some(file) = files.as_ref().and_then(|files| files.load(&path).ok()) else {
                continue;
            };
            disk = file.contents;
            &disk
        };
        for (i, line) in text.lines().enumerate() {
            for (offset, _) in line.match_indices(name) {
                if line[..offset]
                    .chars()
                    .next_back()
                    .is_some_and(identifier_char)
                    || line[offset + name.len()..]
                        .chars()
                        .next()
                        .is_some_and(identifier_char)
                {
                    continue;
                }
                let position = Position::new(i as u32, line[..offset].chars().count() as u32);
                hits.push(Hit::new(
                    path.clone(),
                    position,
                    preview(line),
                    "Text match",
                ));
                if hits.len() == MAX_OCCURRENCES {
                    return hits;
                }
            }
        }
    }
    hits
}

impl Hit {
    fn new(path: PathBuf, position: Position, label: String, kind: &str) -> Self {
        let detail = format!(
            "{}:{}:{} · {kind}",
            path.display(),
            position.line + 1,
            position.character + 1
        );
        Self {
            location: Location { path, position },
            label,
            detail,
        }
    }
}

fn preview(line: &str) -> String {
    line.trim().chars().take(160).collect()
}

fn identifier_char(ch: char) -> bool {
    ch == '_' || ch == '$' || ch.is_alphanumeric()
}

fn identifier_at(text: &str, offset: usize) -> Option<&str> {
    let before = text.get(..offset)?;
    let after = text.get(offset..)?;
    let start = before
        .rfind(|ch| !identifier_char(ch))
        .map(|index| index + before[index..].chars().next().map_or(0, char::len_utf8))
        .unwrap_or(0);
    let end = offset + after.find(|ch| !identifier_char(ch)).unwrap_or(after.len());
    let word = text.get(start..end)?;
    (!word.is_empty() && word.len() <= 256).then_some(word)
}

fn utf16_position(text: &str, offset: usize) -> LspPosition {
    let before = &text[..offset];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let character = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .encode_utf16()
        .count() as u32;
    LspPosition { line, character }
}

fn character_column(text: &str, utf16: u32) -> u32 {
    let mut units = 0;
    text.chars()
        .take_while(|ch| {
            units += ch.len_utf16() as u32;
            units <= utf16
        })
        .count() as u32
}

#[cfg(test)]
mod tests {
    use super::{character_column, identifier_at, utf16_position};

    #[test]
    fn navigation_columns_handle_non_bmp_characters() {
        let text = "// hi\n😀 target";
        let offset = text.find("target").unwrap();
        let pos = utf16_position(text, offset);
        assert_eq!((pos.line, pos.character), (1, 3));
        assert_eq!(character_column("😀 target", 3), 2);
        assert_eq!(identifier_at(text, offset + 3), Some("target"));
        assert_eq!(identifier_at(text, text.len()), Some("target"));
    }
}
