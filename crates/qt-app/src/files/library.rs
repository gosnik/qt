//! Author-owned summaries and prose examples for Story Memory.
//!
//! This is deliberately only an editor for approved local records.  Loading,
//! anchoring and committing happen on the engine worker, never while egui is
//! painting.
use super::*;
use anyhow::{Context, Result, ensure};
use qt_novel::{
    memory_library::{self as store, Anchor, Entry, Kind, Library},
    story_context::Source,
    story_ledger::{DecisionRef, Decisions},
    writer_profile::digest,
};

#[derive(Clone)]
struct Draft {
    kind: Kind,
    label: String,
    text: String,
    reveal: String,
    scenes: BTreeSet<String>,
    decisions: BTreeSet<DecisionRef>,
    selection: Option<(String, [usize; 2], String)>,
}

impl Draft {
    fn summary() -> Self {
        Self {
            kind: Kind::Scene,
            label: String::new(),
            text: String::new(),
            reveal: String::new(),
            scenes: BTreeSet::new(),
            decisions: BTreeSet::new(),
            selection: None,
        }
    }
}

struct Prepared {
    entry: Entry,
    book: Arc<qt_novel::Book>,
    excerpts: Vec<(PathBuf, String)>,
}

enum Job {
    Refresh,
    Load,
    Add(Draft),
    Save(Library),
    Prepare(usize, Draft),
    Replace(usize, Entry, Arc<qt_novel::Book>),
}
enum Output {
    Refreshed(Decisions),
    Loaded(Library, Decisions, Vec<usize>),
    Prepared(Prepared),
    Added(Entry),
    Saved(Library),
}

/// The small authoring surface embedded in Story Context by its owner.
#[derive(Default)]
pub(super) struct LibraryEditor {
    loaded: bool,
    refresh: bool,
    decisions: Decisions,
    library: Library,
    expected: Library,
    draft: Option<Draft>,
    source_issues: Vec<usize>,
    revising: Option<usize>,
    prepared: Option<Prepared>,
    pending: Option<Receiver<Result<Output>>>,
    notice: String,
}

impl LibraryEditor {
    fn run(&mut self, files: &Files, job: Job) {
        let Some(access) = files.access.clone() else {
            self.notice = "Open a local project first.".into();
            return;
        };
        let Some(book) = files.novel.clone() else {
            self.notice =
                "Story Memory needs an existing linear manuscript or project book.".into();
            return;
        };
        let reservation = match job {
            Job::Save(_) | Job::Replace(..) | Job::Prepare(..) => match files.reserve_version() {
                Some(reservation) => Some(reservation),
                None => {
                    self.notice = "Save open edits and wait for pending changes first.".into();
                    return;
                }
            },
            _ => None,
        };
        let check =
            crate::manuscript::authorize(&files.engine, &files.binding, ActionKind::StoryContext);
        let expected = self.expected.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        self.notice.clear();
        files.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let _lease = check().map_err(anyhow::Error::msg)?;
                let _reservation = reservation;
                let root = access.root();
                ensure!(
                    qt_novel::StoryStructure::load(root)?.is_none(),
                    "Use Reader preview for branching manuscripts."
                );
                ensure!(
                    qt_novel::Book::load(root)? == *book,
                    "Manuscript changed. Reload first."
                );
                match job {
                    Job::Refresh => Ok(Output::Refreshed(Decisions::load(root, &book)?)),
                    Job::Load => {
                        let library = store::load(root)?;
                        let issues = store::source_issues(root, &book, &library)?;
                        Ok(Output::Loaded(
                            library,
                            Decisions::load(root, &book)?,
                            issues,
                        ))
                    }
                    Job::Prepare(index, draft) => {
                        let prior = expected.entries.get(index).context("Reload the library.")?;
                        let mut excerpts = Vec::new();
                        let replacement = if prior.kind == Kind::Example {
                            anchor_draft(&access, &book, draft)?
                        } else {
                            let mut entry = prior.clone();
                            entry.text = draft.text.trim().to_owned();
                            entry.label = draft.label.trim().to_owned();
                            entry.decisions = draft.decisions.into_iter().collect();
                            for anchor in &mut entry.sources {
                                let scene = book
                                    .scenes
                                    .iter()
                                    .find(|s| s.id == anchor.scene)
                                    .context("Source scene unavailable.")?;
                                let text = access.load(scene.path())?.contents;
                                anchor.digest = digest(&text);
                                let [start, end] = anchor.span.unwrap_or([0, usize::MAX]);
                                let mut chars =
                                    text.chars().skip(start).take(end.saturating_sub(start));
                                let mut excerpt = chars.by_ref().take(512).collect::<String>();
                                if chars.next().is_some() {
                                    excerpt.push('…');
                                }
                                excerpts.push((scene.path(), excerpt));
                            }
                            entry
                        };
                        ensure!(
                            replacement != *prior,
                            "No source, text or decision changed."
                        );
                        Ok(Output::Prepared(Prepared {
                            entry: replacement,
                            book,
                            excerpts,
                        }))
                    }
                    Job::Replace(index, entry, reviewed) => Ok(Output::Saved(store::revise(
                        root, &reviewed, &expected, index, entry,
                    )?)),
                    Job::Add(draft) => Ok(Output::Added(anchor_draft(&access, &book, draft)?)),
                    Job::Save(draft) => Ok(Output::Saved(store::save(root, &expected, draft)?)),
                }
            })
            .await
            .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }

    pub(super) fn refresh_decisions(&mut self) {
        self.refresh = self.loaded || self.pending.is_some();
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(async_channel::TryRecvError::Empty) => return false,
            Err(_) => Err(anyhow::anyhow!("Story Memory worker stopped")),
        };
        self.pending = None;
        match result {
            Ok(Output::Refreshed(decisions)) => self.decisions = decisions,
            Ok(Output::Prepared(prepared)) => self.prepared = Some(prepared),
            Ok(Output::Loaded(library, decisions, issues)) => {
                self.source_issues = issues;
                self.decisions = decisions;
                self.replace_library(library);
            }
            Ok(Output::Saved(library)) => {
                if let Some(index) = self.revising {
                    self.source_issues.retain(|i| *i != index);
                    self.notice = format!(
                        "Revision {} approved. Previous entry retained in history.",
                        library.revision
                    );
                }
                self.replace_library(library);
                return true;
            }
            Ok(Output::Added(entry)) => {
                self.library.entries.push(entry);
                self.notice = "Draft added. Approve changes to save it.".into();
                self.draft = None;
            }
            Err(error) => self.notice = format!("{error:#}"),
        }
        false
    }
    fn replace_library(&mut self, library: Library) {
        self.revising = None;
        self.prepared = None;
        self.expected = library.clone();
        self.library = library;
        self.loaded = true;
        self.draft = None;
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, files: &mut Files, jump: &mut Option<Source>) {
        if self.loaded && self.pending.is_none() && std::mem::take(&mut self.refresh) {
            self.run(files, Job::Refresh);
        }
        if !self.loaded {
            if self.pending.is_none() && ui.button("Load approved library").clicked() {
                self.run(files, Job::Load);
            }
            if !self.notice.is_empty() {
                ui.label(&self.notice);
            }
            return;
        }
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        ui.weak("Only explicitly approved summaries and examples are available to Story Context.");

        if ui
            .small_button("Reload and discard staged changes")
            .clicked()
        {
            self.run(files, Job::Load);
            return;
        }
        if !self.expected.history.is_empty() {
            ui.collapsing("Earlier approvals", |ui| {
                ui.weak("Private history · excluded from context");
                for old in self.expected.history.iter().rev() {
                    ui.separator();
                    ui.strong(format!(
                        "{} · replaced at revision {}",
                        old.entry.label, old.replaced_at
                    ));
                    ui.label(&old.entry.text);
                    show_evidence(ui, &old.entry);
                }
            });
        }
        if let Some(index) = self.revising
            && let Some(Prepared {
                entry,
                book,
                excerpts,
            }) = &self.prepared
        {
            ui.strong("Previously approved");
            let old = &self.expected.entries[index];
            ui.label(&old.text);
            show_evidence(ui, old);
            ui.separator();
            ui.strong(format!("Replacement · {}", entry.label));
            ui.label(&entry.text);
            show_evidence(ui, entry);
            for (path, excerpt) in excerpts {
                if ui.link(path.display().to_string()).clicked() {
                    files.open_source(path.clone());
                }
                ui.weak(excerpt);
            }
            for reference in &entry.decisions {
                if let Some(d) = self.decisions.resolve(reference) {
                    ui.label(format!("{} = {}", d.property, d.value));
                }
            }
            ui.weak("Approval keeps the earlier version in private history.");
            if ui.button("Approve replacement").clicked() {
                self.run(files, Job::Replace(index, entry.clone(), book.clone()));
            } else if ui.small_button("Back to draft").clicked() {
                self.prepared = None;
            }
            return;
        }
        let mut remove = None;
        let mut revise = None;
        let can_revise = self.draft.is_none() && self.library == self.expected;
        for (index, entry) in self.library.entries.iter().enumerate() {
            if self.revising.is_some_and(|i| i != index) {
                continue;
            }
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} · {}", kind_name(entry.kind), entry.label));
                    if can_revise && ui.small_button("Revise").clicked() {
                        revise = Some(index);
                    }
                    if self.draft.is_none() && ui.small_button("Remove").clicked() {
                        remove = Some(index);
                    }
                });
                ui.label(&entry.text);
                if self.source_issues.contains(&index) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Source or reveal changed · excluded from context",
                    );
                }
                for reference in &entry.decisions {
                    if let Some(decision) = self.decisions.resolve(reference) {
                        ui.weak(format!("Reader #{} · {}", reference.id, decision.property));
                    } else {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!(
                                "Stale reader decision #{} · excluded from context",
                                reference.id
                            ),
                        );
                    }
                }
                let count = entry.sources.len();
                let title = format!(
                    "{} source{}{}",
                    count,
                    if count == 1 { "" } else { "s" },
                    reveal_label(&entry.reveal)
                );
                ui.collapsing(title, |ui| {
                    for anchor in &entry.sources {
                        let Some(scene) = files.novel.as_ref().and_then(|book| {
                            book.scenes.iter().find(|scene| scene.id == anchor.scene)
                        }) else {
                            ui.weak(format!("Missing scene · {}", anchor.scene));
                            continue;
                        };
                        let label = if scene.title.trim().is_empty() {
                            &scene.id
                        } else {
                            &scene.title
                        };
                        if ui
                            .small_button(format!("Open · {label}"))
                            .on_hover_text(scene.path().display().to_string())
                            .clicked()
                        {
                            *jump = Some(Source {
                                path: scene.path(),
                                revision: anchor.digest.clone(),
                                span: anchor.span,
                            });
                        }
                    }
                });
            });
        }
        if let Some(index) = revise {
            let old = &self.library.entries[index];
            let mut draft = Draft {
                kind: old.kind,
                label: old.label.clone(),
                text: old.text.clone(),
                reveal: old.reveal.clone(),
                scenes: old.sources.iter().map(|a| a.scene.clone()).collect(),
                decisions: old.decisions.iter().cloned().collect(),
                selection: None,
            };
            if old.kind == Kind::Example {
                let Some(((_, id), span, text)) =
                    active_selection(files).filter(|((_, id), _, _)| id == &old.sources[0].scene)
                else {
                    self.notice = format!(
                        "Select replacement text in saved scene {} first.",
                        old.sources[0].scene
                    );
                    return;
                };
                draft.text = text.clone();
                draft.selection = Some((id, span, text));
            }
            self.notice.clear();
            self.revising = Some(index);
            self.draft = Some(draft);
        }
        if let Some(index) = remove {
            self.source_issues.retain_mut(|i| {
                if *i == index {
                    return false;
                }
                if *i > index {
                    *i -= 1;
                }
                true
            });
            self.library.entries.remove(index);
            self.notice = "Removal pending approval.".into();
        }
        ui.separator();
        if self.draft.is_none() {
            if ui.button("New summary").clicked() {
                self.draft = Some(Draft::summary());
            }
            if let Some((scene, span, text)) = active_selection(files) {
                if ui.button("New example from selection").clicked() {
                    let mut draft = Draft::summary();
                    draft.kind = Kind::Example;
                    draft.label = scene.0;
                    draft.text = text.clone();
                    draft.selection = Some((scene.1, span, text));
                    self.draft = Some(draft);
                }
            } else {
                ui.weak("Examples require an exact selection in a saved scene.");
            }
        }
        if let Some(draft) = &mut self.draft {
            let old = self.revising.map(|i| &self.expected.entries[i]);
            if let Some(entry) = old {
                ui.strong("Revise from saved sources");
                show_evidence(ui, entry);
                ui.weak("Review the saved scenes first. The source scenes and reveal stay fixed.");
            }
            edit_draft(ui, files, draft, old.is_some());
            draft.decisions.retain(|reference| {
                if self.decisions.resolve(reference).is_some() {
                    return true;
                }
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Reader decision #{} changed.", reference.id),
                );
                !ui.push_id(reference.id, |ui| {
                    ui.small_button("Remove stale dependency").clicked()
                })
                .inner
            });
            if self.decisions.choices().next().is_some() {
                ui.collapsing("Depends on reader decisions", |ui| {
                    ui.weak("Available after every selected reveal.");
                    for decision in self.decisions.choices() {
                        let mut checked = draft.decisions.contains(&decision.reference);
                        let reveal = files
                            .novel
                            .as_ref()
                            .and_then(|b| b.scenes.get(decision.reveal))
                            .map_or("Unavailable", |scene| &scene.title);
                        let label = format!(
                            "#{} · {} = {} · from {}",
                            decision.reference.id, decision.property, decision.value, reveal
                        );
                        let fixed = old.is_some_and(|e| e.decisions.contains(&decision.reference));
                        if ui
                            .add_enabled(!fixed, egui::Checkbox::new(&mut checked, label))
                            .changed()
                        {
                            if checked {
                                draft.decisions.insert(decision.reference.clone());
                            } else {
                                draft.decisions.remove(&decision.reference);
                            }
                        }
                    }
                });
            }
            let enough = old.is_none_or(|e| draft.decisions.len() >= e.decisions.len());
            if !enough {
                ui.weak("Choose an approved replacement for each stale decision.");
            }
            let ready = enough
                && draft
                    .decisions
                    .iter()
                    .all(|r| self.decisions.resolve(r).is_some())
                && !draft.label.trim().is_empty()
                && !draft.text.trim().is_empty()
                && (draft.kind == Kind::Example || !draft.scenes.is_empty());
            ui.horizontal_wrapped(|ui| {
                if ui.button("Discard draft").clicked() {
                    self.draft = None;
                    self.revising = None;
                } else if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(if self.revising.is_some() {
                            "Review replacement"
                        } else {
                            "Add for approval"
                        }),
                    )
                    .clicked()
                    && let Some(draft) = &self.draft
                {
                    let job = if let Some(i) = self.revising {
                        Job::Prepare(i, draft.clone())
                    } else {
                        Job::Add(draft.clone())
                    };
                    self.run(files, job);
                }
            });
        }
        if self.library != self.expected && ui.button("Approve library changes").clicked() {
            self.run(files, Job::Save(self.library.clone()));
        }
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Scene => "Scene",
        Kind::Chapter => "Chapter",
        Kind::Act => "Act",
        Kind::Novel => "Novel",
        Kind::Example => "Example",
    }
}
fn reveal_label(reveal: &str) -> String {
    if reveal.trim().is_empty() {
        String::new()
    } else {
        format!(" · reveal after {reveal}")
    }
}

fn show_evidence(ui: &mut egui::Ui, entry: &Entry) {
    for source in &entry.sources {
        let range = source
            .span
            .map_or(String::new(), |[a, b]| format!(" · characters {a}–{b}"));
        ui.weak(format!(
            "{}{} · {}",
            source.scene,
            range,
            &source.digest[..8]
        ))
        .on_hover_text(&source.digest);
    }
    if !entry.reveal.is_empty() {
        ui.weak(format!("Reveal · {}", entry.reveal));
    }
    for r in &entry.decisions {
        ui.weak(format!("Reader #{} · {}", r.id, &r.revision[..8]))
            .on_hover_text(&r.revision);
    }
}

fn edit_draft(ui: &mut egui::Ui, files: &Files, draft: &mut Draft, revising: bool) {
    ui.separator();
    if !revising && draft.kind != Kind::Example {
        egui::ComboBox::from_label("Summary level")
            .selected_text(kind_name(draft.kind))
            .show_ui(ui, |ui| {
                for kind in [Kind::Scene, Kind::Chapter, Kind::Act, Kind::Novel] {
                    ui.selectable_value(&mut draft.kind, kind, kind_name(kind));
                }
            });
    }
    ui.add(
        egui::TextEdit::singleline(&mut draft.label).hint_text("Label / tags (POV, tone, purpose)"),
    );
    if draft.kind == Kind::Example {
        ui.label(&draft.text);
    } else {
        ui.add(
            egui::TextEdit::multiline(&mut draft.text)
                .desired_rows(3)
                .hint_text("Author-approved summary"),
        );
    }
    if !revising && draft.kind != Kind::Example {
        ui.label("Explicit source scenes");
        if let Some(book) = &files.novel {
            for scene in &book.scenes {
                let mut selected = draft.scenes.contains(&scene.id);
                if ui.checkbox(&mut selected, &scene.title).changed() {
                    if selected {
                        draft.scenes.insert(scene.id.clone());
                    } else {
                        draft.scenes.remove(&scene.id);
                    }
                }
            }
        }
    } else if let Some((scene, span, _)) = &draft.selection {
        ui.weak(format!(
            "Exact selection · {scene} · characters {}–{}",
            span[0], span[1]
        ));
    }
    if !revising && let Some(book) = &files.novel {
        ui.horizontal(|ui| {
            ui.label("Reveal scene (optional)");
            egui::ComboBox::from_id_salt("library-reveal")
                .selected_text(if draft.reveal.is_empty() {
                    "None"
                } else {
                    &draft.reveal
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.reveal, String::new(), "None");
                    for scene in &book.scenes {
                        ui.selectable_value(&mut draft.reveal, scene.id.clone(), &scene.title);
                    }
                });
        });
    }
}

fn active_selection(files: &Files) -> Option<((String, String), [usize; 2], String)> {
    let scene = files.selected_scene()?;
    let doc = files.active()?;
    ensure_saved(doc)?;
    let mut span = files.atlas_selection()?;
    span.sort();
    let text = doc
        .text()
        .chars()
        .skip(span[0])
        .take(span[1] - span[0])
        .collect::<String>();
    (!text.trim().is_empty()).then_some(((scene.title, scene.id), span, text))
}
fn ensure_saved(doc: &Document) -> Option<()> {
    (!doc.dirty() && !doc.saving() && !doc.conflict()).then_some(())
}

fn anchor_draft(access: &EditorFiles, book: &qt_novel::Book, draft: Draft) -> Result<Entry> {
    let selected: Vec<_> = if let Some((scene, span, text)) = draft.selection {
        vec![(scene, span, Some(text))]
    } else {
        draft
            .scenes
            .into_iter()
            .map(|scene| (scene, [0, 0], None))
            .collect()
    };
    ensure!(!selected.is_empty(), "Choose at least one source scene.");
    let mut sources = Vec::with_capacity(selected.len());
    for (id, span, exact) in selected {
        let scene = book
            .scenes
            .iter()
            .find(|scene| scene.id == id)
            .context("Source scene changed. Reload the manuscript first.")?;
        let contents = access.load(scene.path())?.contents;
        let span = exact
            .as_ref()
            .map(|expected| {
                let observed = contents
                    .chars()
                    .skip(span[0])
                    .take(span[1].saturating_sub(span[0]))
                    .collect::<String>();
                ensure!(
                    observed == *expected,
                    "Source selection changed. Reselect it before approving."
                );
                Ok(span)
            })
            .transpose()?;
        sources.push(Anchor {
            scene: id,
            digest: digest(&contents),
            span,
        });
    }
    Ok(Entry {
        decisions: draft.decisions.into_iter().collect(),
        kind: draft.kind,
        label: draft.label.trim().to_owned(),
        text: if draft.kind == Kind::Example {
            draft.text
        } else {
            draft.text.trim().to_owned()
        },
        sources,
        reveal: draft.reveal,
    })
}
