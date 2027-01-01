//! The editor owns prose. Notebook forms work against a single guarded JSON revision.
use super::{ActionKind, Files, UiBinding, editorial_job};
use anyhow::{Context, Result, ensure};
use qt_core::{Engine, editor_files::EditorFiles};
use qt_novel::{Bible, BibleChange, Book, KnowledgeFact, Standing, StoryEntry};
use std::{path::Path, sync::Arc};
mod records;

const NOTES: &str = "story/notes.json";

enum Request {
    Load,
    Change(BibleChange),
    NoteState(usize, Standing),
    RecordEdit(records::Edit),
    Append(StoryEntry, String),
    Knowledge(String, String),
    Continuity(String),
}

enum Response {
    Loaded(Arc<Bible>),
    Saved(Arc<Bible>),
    Knowledge(String, String, Vec<KnowledgeFact>),
    Continuity(String, String),
}

fn execute(
    root: &Path,
    book: &Book,
    previous: Option<&Bible>,
    request: Request,
) -> Result<Response> {
    let access = EditorFiles::open(root)?;
    let original = access.load(NOTES)?.contents;
    if matches!(request, Request::Load) {
        return Ok(Response::Loaded(Arc::new(Bible::parse(original)?)));
    }
    let bible = previous.context("Load the story bible first.")?;
    ensure!(
        original == bible.original(),
        "Notebook changed. Reload the story bible before continuing."
    );
    let updated = match request {
        Request::Load => anyhow::bail!("Unexpected reload"),
        Request::Append(entry, id) => {
            ensure!(
                book.scenes.iter().any(|s| s.id == id),
                "Select a source scene."
            );
            entry.append(&original, &id)?
        }
        Request::Change(change) => bible.changed(change)?,
        Request::NoteState(index, state) => {
            let mut data: serde_json::Value = serde_json::from_str(&original)?;
            let note = data
                .get_mut("notes")
                .and_then(|v| v.as_array_mut())
                .and_then(|notes| notes.get_mut(index))
                .context("Note no longer exists")?;
            let object = note.as_object_mut().context("Invalid note")?;
            object.insert("state".into(), serde_json::json!(state.label()));
            serde_json::to_string_pretty(&data)?
        }
        Request::RecordEdit(edit) => edit.apply(&original)?,
        Request::Knowledge(id, through) => {
            let facts = bible.knowledge(book, &id, &through)?;
            return Ok(Response::Knowledge(id, through, facts));
        }
        Request::Continuity(through) => {
            let text = qt_novel::report(root, book, "continuity", "", Some(&through))?;
            return Ok(Response::Continuity(through, text));
        }
    };
    let next = Bible::parse(updated)?;
    access.save(NOTES, &original, next.original())?;
    Ok(Response::Saved(Arc::new(next)))
}

/// A disclosure is a visit to the selected scene, independent of the note's source.
fn reveal(
    ui: &mut egui::Ui,
    data: &Bible,
    note: &serde_json::Value,
    scene: &qt_novel::Scene,
) -> Option<StoryEntry> {
    let id = note["id"].as_str()?;
    let mut choice = None;
    let disclosed = note["reader_at"]
        .as_array()
        .is_some_and(|list| list.iter().any(|v| v == &scene.id));
    if ui
        .add_enabled(
            !disclosed,
            egui::Button::new(if disclosed {
                "Reader knows here"
            } else {
                "Reveal to reader here"
            })
            .small(),
        )
        .clicked()
    {
        choice = Some(String::new());
    }
    ui.menu_button("Reveal to character", |ui| {
        ui.weak(format!("Learns in {} · {}", scene.title, scene.id));
        let mut count = 0;
        egui::ScrollArea::vertical()
            .max_height(240.)
            .show(ui, |ui| {
                for person in data
                    .entries
                    .values()
                    .filter(|entry| entry.kind == "character")
                {
                    count += 1;
                    let known = note["known_by"].as_array().is_some_and(|list| {
                        list.iter().any(|event| {
                            event["scene"] == scene.id && event["character_id"] == person.id
                        })
                    });
                    let label = format!("{} · @{}", person.name, person.id);
                    if ui
                        .add_enabled(!known, egui::Button::selectable(known, label))
                        .clicked()
                    {
                        choice = Some(format!("@{}", person.id));
                        ui.close();
                    }
                }
            });
        if count == 0 {
            ui.weak("Add a character to the story bible first.");
        }
    });
    choice.map(|known_by| StoryEntry::Reveal {
        id: id.into(),
        expected: note.clone(),
        reader: known_by.is_empty(),
        known_by,
    })
}

#[derive(Default)]
pub(super) struct Panel {
    bible: Option<Arc<Bible>>,
    pending: Option<async_channel::Receiver<Result<Response>>>,
    message: String,
    selected: String,
    filter: String,
    form: Form,
    report: Option<Response>,
    records: records::Panel,
}

#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Browse,
    New,
    Edit,
    Link,
    EditLink,
    Note,
}

#[derive(Default)]
struct Form {
    mode: Mode,
    id: String,
    name: String,
    detail: String,
    aliases: String,
    kind: String,
    target: String,
    known_by: String,
    approved: bool,
    source: String,
    link_index: usize,
}

impl Panel {
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        engine: &Engine,
        binding: &Option<UiBinding>,
        files: &mut Files,
        book: &Book,
        scene: Option<&str>,
    ) {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(async_channel::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    Err(anyhow::anyhow!("Notebook worker stopped."))
                }
            };
            self.pending = None;
            self.message.clear();
            match result {
                Ok(Response::Saved(next)) => {
                    self.records = records::Panel::default();
                    if self.form.mode == Mode::New
                        || (self.form.mode == Mode::EditLink
                            && self.selected != self.form.target
                            && self.selected != self.form.id)
                    {
                        self.selected = self.form.id.trim().into();
                    }
                    self.form = Form::default();
                    self.bible = Some(next);
                    self.message = "Story bible saved.".into();
                }
                Ok(Response::Loaded(next)) => {
                    self.records = records::Panel::default();
                    self.bible = Some(next);
                    self.form = Form::default();
                }
                Ok(report) => self.report = Some(report),
                Err(error) => self.message = format!("{error:#}"),
            }
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            let label = if self.bible.is_none() {
                "Load story bible"
            } else if self.form.mode == Mode::Browse {
                "Reload story bible"
            } else {
                "Discard form and reload"
            };
            if ui.button(label).clicked() {
                request = Some(Request::Load);
            }
            if ui.small_button("Open JSON").clicked() {
                files.open_source(NOTES.into());
            }
        });
        if let Some(data) = self.bible.clone() {
            if self.form.mode == Mode::Browse {
                self.browse(ui, files, book, scene, &data, &mut request);
            } else if let Some(edit) = self.form.draw(ui, &data, book) {
                request = Some(edit);
            }
        }
        let Some(request) = request else { return };
        self.report = None;
        let previous = self.bible.clone();
        match editorial_job(
            engine,
            binding,
            ActionKind::StoryBible,
            files,
            book,
            move |root, book| execute(root, book, previous.as_deref(), request),
        ) {
            Ok(rx) => self.pending = Some(rx),
            Err(error) => self.message = error,
        }
    }

    fn browse(
        &mut self,
        ui: &mut egui::Ui,
        files: &mut Files,
        book: &Book,
        scene: Option<&str>,
        data: &Bible,
        request: &mut Option<Request>,
    ) {
        let source = scene.unwrap_or_default();
        self.records.ui(ui, files, book, source, data, request);
        if ui.button("New entry").clicked() {
            self.form = Form {
                mode: Mode::New,
                kind: "character".into(),
                source: source.into(),
                ..Default::default()
            };
        }
        // Include legacy notes without a subject ID as well as linked notes.
        if let Ok(notebook) = serde_json::from_str::<serde_json::Value>(data.original())
            && let Some(notes) = notebook.get("notes").and_then(|v| v.as_array())
        {
            ui.collapsing("Author notes", |ui| {
                for (index, note) in notes.iter().enumerate() {
                    ui.push_id(("author-note", index), |ui| {
                        let text = |key: &str| note.get(key).and_then(|v| v.as_str()).unwrap_or("");
                        ui.label(format!(
                            "{} · {} · {}",
                            text("subject"),
                            text("attribute"),
                            text("claim")
                        ));
                        ui.weak(format!("{} · {}", text("kind"), text("state")));
                        if let Some(sources) = note.get("sources").and_then(|v| v.as_array()) {
                            for source in sources {
                                if let Some(id) = source.get("scene").and_then(|v| v.as_str()) {
                                    scene_link(ui, files, book, "Source", id);
                                }
                            }
                        }
                        ui.horizontal_wrapped(|ui| {
                            if text("state") != "approved"
                                && ui.small_button("Approve note").clicked()
                            {
                                *request = Some(Request::NoteState(index, Standing::Approved));
                            }
                            if text("state") != "proposed"
                                && ui.small_button("Reopen note").clicked()
                            {
                                *request = Some(Request::NoteState(index, Standing::Proposed));
                            }
                            if !text("id").is_empty()
                                && let Some(scene) = book.scenes.iter().find(|s| s.id == source)
                                && let Some(entry) = reveal(ui, data, note, scene)
                            {
                                *request = Some(Request::Append(entry, source.into()));
                            }
                        });
                    });
                }
            });
        }
        if data.entries.is_empty() {
            ui.weak("Add a character, place or object from a scene.");
        } else {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Find a name or ID"));
            let filter = self.filter.to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("entries")
                .max_height(120.)
                .show(ui, |ui| {
                    for (id, entry) in &data.entries {
                        if !filter.is_empty()
                            && !entry.name.to_lowercase().contains(&filter)
                            && !id.to_lowercase().contains(&filter)
                        {
                            continue;
                        }
                        if ui
                            .selectable_value(
                                &mut self.selected,
                                id.clone(),
                                format!("{} · @{id}", entry.name),
                            )
                            .changed()
                        {
                            self.report = None;
                        }
                    }
                });
        }
        if let Some(entry) = data.entries.get(&self.selected) {
            ui.separator();
            ui.strong(&entry.name);
            ui.weak(format!("{} · @{}", entry.kind, entry.id));
            ui.label(&entry.description);
            evidence(ui, files, book, &entry.sources);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Edit profile").clicked() {
                    self.form = Form {
                        mode: Mode::Edit,
                        id: entry.id.clone(),
                        name: entry.name.clone(),
                        detail: entry.description.clone(),
                        aliases: entry.confirmed_aliases.join("\n"),
                        ..Default::default()
                    };
                }
                if ui.small_button("Add link").clicked() {
                    self.form = Form {
                        mode: Mode::Link,
                        id: entry.id.clone(),
                        source: source.into(),
                        ..Default::default()
                    };
                }
                if ui.small_button("Add note").clicked() {
                    self.form = Form {
                        mode: Mode::Note,
                        id: entry.id.clone(),
                        kind: "fact".into(),
                        source: source.into(),
                        ..Default::default()
                    };
                }
            });
            for (index, link) in data
                .links
                .iter()
                .enumerate()
                .filter(|(_, l)| l.from == entry.id || l.to == entry.id)
            {
                ui.push_id(index, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (id, label) in [(&link.from, Some(&link.label)), (&link.to, None)] {
                            if ui.link(&data.entries[id].name).clicked() {
                                self.selected = id.clone();
                                self.report = None;
                            }
                            if let Some(text) = label {
                                ui.label(text);
                            }
                        }
                    });
                    ui.weak(link.state.label());
                    evidence(ui, files, book, &link.sources);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Edit relationship").clicked() {
                            self.form = Form {
                                mode: Mode::EditLink,
                                link_index: index,
                                name: link.label.clone(),
                                id: link.from.clone(),
                                target: link.to.clone(),
                                ..Default::default()
                            };
                        }
                        let options: &[_] = if link.state == Standing::Proposed {
                            &[
                                ("Approve", Standing::Approved),
                                ("Reject", Standing::Rejected),
                            ]
                        } else {
                            &[("Reopen", Standing::Proposed)]
                        };
                        for &(title, state) in options {
                            if ui.small_button(title).clicked() {
                                *request =
                                    Some(Request::Change(BibleChange::Review { index, state }));
                            }
                        }
                    });
                });
            }
            ui.collapsing("All author notes", |ui| {
                for (_, fact) in data
                    .facts
                    .iter()
                    .filter(|(id, _)| id.as_ref() == Some(&entry.id))
                {
                    ui.label(fact);
                }
            });
        }
        ui.separator();
        let Some(through) = book.scenes.iter().find(|s| s.id == source) else {
            ui.weak("Select a scene for knowledge and continuity checks.");
            return;
        };
        ui.label(format!("Through {} · {}", through.title, source));
        if let Some(entry) = data
            .entries
            .get(&self.selected)
            .filter(|e| e.kind == "character")
            && ui
                .button(format!("What does {} know?", entry.name))
                .clicked()
        {
            *request = Some(Request::Knowledge(entry.id.clone(), source.into()));
        }
        if ui.button("Check continuity").clicked() {
            *request = Some(Request::Continuity(source.into()));
        }
        match &self.report {
            Some(Response::Knowledge(id, end, facts)) if id == &self.selected && end == source => {
                if facts.is_empty() {
                    ui.weak("No approved knowledge yet.");
                }
                for fact in facts {
                    ui.label(&fact.text);
                    scene_link(ui, files, book, "Learned", &fact.learned);
                    for id in &fact.sources {
                        scene_link(ui, files, book, "Source", id);
                    }
                }
            }
            Some(Response::Continuity(end, text)) if end == source => {
                ui.label(text);
            }
            _ => {}
        }
    }
}

fn scene_link(ui: &mut egui::Ui, files: &mut Files, book: &Book, label: &str, id: &str) {
    if let Some(scene) = book.scenes.iter().find(|s| s.id == id) {
        if ui
            .link(format!("{label} · {} · {id}", scene.title))
            .clicked()
        {
            files.open_source(scene.path());
        }
    } else {
        ui.weak(format!("Missing scene · {id}"));
    }
}
fn evidence(ui: &mut egui::Ui, files: &mut Files, book: &Book, items: &[qt_novel::Evidence]) {
    for item in items {
        scene_link(ui, files, book, "Source", &item.scene);
        if !item.quote.is_empty() {
            ui.weak(&item.quote);
        }
    }
}

fn endpoint(ui: &mut egui::Ui, data: &Bible, label: &str, selected: &mut String) {
    ui.label(label);
    let caption = data.entries.get(selected).map_or_else(
        || "Select entry".to_owned(),
        |entry| format!("{} · @{selected}", entry.name),
    );
    egui::ComboBox::from_id_salt(("relationship", label))
        .selected_text(caption)
        .truncate()
        .show_ui(ui, |ui| {
            for (id, entry) in &data.entries {
                ui.selectable_value(selected, id.clone(), format!("{} · @{id}", entry.name));
            }
        });
}

impl Form {
    fn draw(&mut self, ui: &mut egui::Ui, data: &Bible, book: &Book) -> Option<Request> {
        let title = match self.mode {
            Mode::Browse => return None,
            Mode::Edit => "Edit profile",
            Mode::New => "New entry",
            Mode::Link => "New relationship",
            Mode::EditLink => "Edit relationship",
            Mode::Note => "New note",
        };
        ui.strong(title);
        if self.mode == Mode::New {
            ui.label("Stable ID");
            ui.add(egui::TextEdit::singleline(&mut self.id).hint_text("e.g. kit"));
        } else if self.mode == Mode::EditLink {
            endpoint(ui, data, "From", &mut self.id);
        } else {
            ui.label(format!("@{}", self.id));
        }
        if matches!(self.mode, Mode::New | Mode::Note) {
            let kinds: &[_] = if self.mode == Mode::New {
                &["character", "location", "object", "organisation", "world"]
            } else {
                &["fact", "belief", "secret"]
            };
            egui::ComboBox::from_id_salt("kind")
                .selected_text(&self.kind)
                .show_ui(ui, |ui| {
                    for &kind in kinds {
                        ui.selectable_value(&mut self.kind, kind.into(), kind);
                    }
                });
        }
        ui.label(match self.mode {
            Mode::Link | Mode::EditLink => "Relationship",
            Mode::Note => "Attribute",
            _ => "Name",
        });
        ui.text_edit_singleline(&mut self.name);
        if matches!(self.mode, Mode::Link | Mode::EditLink) {
            endpoint(ui, data, "To", &mut self.target);
            if self.mode == Mode::EditLink {
                ui.weak("Changing either entry or the relationship sends it back for review.");
            } else {
                ui.weak("New links are proposed until reviewed.");
            }
        } else {
            ui.label(if self.mode == Mode::Note {
                "Claim"
            } else {
                "Description"
            });
            ui.add(egui::TextEdit::multiline(&mut self.detail).desired_rows(2));
        }
        if self.mode == Mode::Edit {
            ui.label("Confirmed aliases");
            ui.add(
                egui::TextEdit::multiline(&mut self.aliases)
                    .desired_rows(2)
                    .hint_text("One per line, exact spelling"),
            );
            ui.weak(
                "Shared names stay unlinked. Include the display name to link it automatically.",
            );
        }
        if self.mode == Mode::Note {
            ui.label("Known by");
            ui.add(egui::TextEdit::singleline(&mut self.known_by).hint_text("@kit, @ada"));
            ui.checkbox(&mut self.approved, "Approve this note");
        }
        if self.mode != Mode::Edit && self.mode != Mode::EditLink {
            ui.label("Source scene");
            let current = book.scenes.iter().find(|s| s.id == self.source);
            egui::ComboBox::from_id_salt("source")
                .selected_text(current.map_or("Choose scene", |s| s.title.as_str()))
                .show_ui(ui, |ui| {
                    for s in &book.scenes {
                        ui.selectable_value(
                            &mut self.source,
                            s.id.clone(),
                            format!("{} · {}", s.title, s.id),
                        );
                    }
                });
        }
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            save = ui.button("Save entry").clicked();
            if ui.button("Cancel").clicked() {
                *self = Self::default();
            }
        });
        if !save {
            return None;
        }
        let entry = match self.mode {
            Mode::Browse => return None,
            Mode::Edit => {
                return Some(Request::Change(BibleChange::Profile {
                    confirmed_aliases: self.aliases.lines().map(str::to_owned).collect(),
                    id: self.id.clone(),
                    name: self.name.clone(),
                    description: self.detail.clone(),
                }));
            }
            Mode::EditLink => {
                return Some(Request::Change(BibleChange::Link {
                    index: self.link_index,
                    from: self.id.clone(),
                    to: self.target.clone(),
                    label: self.name.clone(),
                }));
            }
            Mode::New => StoryEntry::Entity {
                id: self.id.clone(),
                kind: self.kind.clone(),
                name: self.name.clone(),
                description: self.detail.clone(),
                quote: String::new(),
            },
            Mode::Link => StoryEntry::Relationship {
                from: self.id.clone(),
                label: self.name.clone(),
                to: self.target.clone(),
                quote: String::new(),
            },
            Mode::Note => StoryEntry::Record {
                kind: self.kind.clone(),
                subject: format!("@{}", self.id),
                attribute: self.name.clone(),
                claim: self.detail.clone(),
                known_by: self.known_by.clone(),
                quote: String::new(),
                state: if self.approved {
                    "approved"
                } else {
                    "proposed"
                }
                .into(),
            },
        };
        Some(Request::Append(entry, self.source.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_external_notebook_edits_and_invalid_sources() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut book = Book::create(root, "Harbour").unwrap();
        book.add_scene(root, "Arrival").unwrap();
        let Response::Loaded(previous) = execute(root, &book, None, Request::Load).unwrap() else {
            panic!()
        };
        let change = || {
            Request::Append(
                StoryEntry::Entity {
                    id: "kit".into(),
                    kind: "character".into(),
                    name: "Kit".into(),
                    description: String::new(),
                    quote: String::new(),
                },
                "scene-001".into(),
            )
        };
        let Response::Saved(current) = execute(root, &book, Some(&previous), change()).unwrap()
        else {
            panic!()
        };
        assert!(current.entries.contains_key("kit"));
        let profile = |aliases: Vec<String>| {
            Request::Change(BibleChange::Profile {
                id: "kit".into(),
                name: "Kit".into(),
                description: "Pilot".into(),
                confirmed_aliases: aliases,
            })
        };
        let Response::Saved(updated) = execute(
            root,
            &book,
            Some(&current),
            profile(vec![" The Pilot ".into(), "The Pilot".into()]),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(updated.entries["kit"].confirmed_aliases, ["The Pilot"]);
        assert_eq!(updated.entries["kit"].sources[0].scene, "scene-001");
        assert!(execute(root, &book, Some(&updated), profile(vec!["@bad".into()])).is_err());
        let Response::Saved(current) =
            execute(root, &book, Some(&updated), profile(vec![])).unwrap()
        else {
            panic!()
        };
        assert!(current.entries["kit"].confirmed_aliases.is_empty());
        assert!(
            execute(root, &book, Some(&previous), change())
                .err()
                .unwrap()
                .to_string()
                .contains("Notebook changed")
        );
        let Request::Append(new, _) = change() else {
            unreachable!()
        };
        assert!(
            execute(
                root,
                &book,
                Some(&current),
                Request::Append(new, "missing".into())
            )
            .err()
            .unwrap()
            .to_string()
            .contains("Select a source scene")
        );
        assert_eq!(
            std::fs::read_to_string(root.join(NOTES)).unwrap(),
            current.original()
        );
    }
}
