//! The Story tab is an author view. Hover never includes the unrestricted
//! description, and reference rows are scoped to the active draft.
use super::*;
use qt_novel::{
    Bible, Book, StoryStructure, Viewpoint,
    symbols::{Identity, Mention, RouteScope},
};

pub(super) enum Select {
    Profile(String),
    References(String),
}

pub(super) struct Data {
    pub(super) names: alias::Names,
    pub(super) hits: Option<Vec<Hit>>,
    pub(super) routes: Option<Vec<String>>,
    bible: Bible,
    rows: Vec<Mention>,
    scope: String,
    facts: BTreeMap<String, Vec<String>>,
    pub(super) pin: Pin,
}

#[derive(Clone)]
pub(super) struct Pin {
    book: Option<Arc<Book>>,
    pub(super) notebook: String,
    branched: bool,
    pub(super) route: Option<Arc<RouteScope>>,
}

fn snapshot(root: &Path, book: Option<&Book>) -> anyhow::Result<(String, bool)> {
    let notes = match EditorFiles::open(root)?.load("story/notes.json") {
        Ok(file) => file.contents,
        Err(qt_core::editor_files::EditorFileError::Io { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            qt_novel::starter_notes()
        }
        Err(err) => return Err(err.into()),
    };
    let matches = match book {
        Some(expected) => Book::load(root)?.eq(expected),
        None => !root.join("novel.json").try_exists()?,
    };
    anyhow::ensure!(matches, "Manuscript changed. Reload the project.");
    let branched = StoryStructure::load(root)?.is_some();
    Ok((notes, branched))
}

impl Pin {
    pub(super) fn choose(&self, source: &Source, name: Option<String>) -> anyhow::Result<Response> {
        let book = self
            .book
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("No manuscript"))?;
        let scene = book
            .scenes
            .iter()
            .find(|s| s.path() == source.path)
            .ok_or_else(|| anyhow::anyhow!("No scene selected"))?;
        if let Some(name) = name {
            let bible = Bible::parse(
                EditorFiles::open(&source.root)?
                    .load("story/notes.json")?
                    .contents,
            )?;
            anyhow::ensure!(
                qt_novel::writer_profile::digest(bible.original()) == self.notebook,
                "Notebook changed."
            );
            let who = if scene.pov.trim().is_empty() {
                Viewpoint::Reader
            } else {
                Viewpoint::Character(scene.pov.trim().into())
            };
            let projection = bible.route_disclosures(&source.root, book, &scene.id, &name, &who)?;
            projection.verify(&source.root)?;
            self.verify(&source.root)?;
            Ok(Response::Projection(Arc::new(projection)))
        } else {
            Ok(Response::Routes(qt_novel::ReadingRoute::names_at(
                &source.root,
                &scene.id,
            )?))
        }
    }
    pub(super) fn verify(&self, root: &Path) -> anyhow::Result<()> {
        if let Some(route) = &self.route {
            route.verify(root)?;
        }
        let (notes, branched) = snapshot(root, self.book.as_deref())?;
        anyhow::ensure!(
            self.branched == branched && self.notebook == qt_novel::writer_profile::digest(&notes),
            "Story context changed. Refresh to see current references."
        );
        Ok(())
    }
}

impl Data {
    pub(super) fn read(
        source: &Source,
        text: &str,
        book: Option<Arc<Book>>,
    ) -> anyhow::Result<Self> {
        let (notes, branched) = snapshot(&source.root, book.as_deref())?;
        let pin = Pin {
            book: book.clone(),
            notebook: qt_novel::writer_profile::digest(&notes),
            branched,
            route: None,
        };
        let bible = Bible::parse(notes)?;
        let rows = bible.mentions(text)?;
        let mut facts = BTreeMap::new();
        let mut scope = "Draft only · no scene context".to_owned();
        if let Some(book) = book.as_ref()
            && let Some(scene) = book.scenes.iter().find(|s| s.path() == source.path)
        {
            if branched {
                scope = "Branching story · facts hidden until a route is selected".into();
            } else {
                let pov = scene.pov.trim();
                let who = if pov.is_empty() {
                    Viewpoint::Reader
                } else {
                    Viewpoint::Character(pov.into())
                };
                let label = if pov.is_empty() { "Reader" } else { pov };
                scope = format!("{label} · before {}", scene.id);
                facts = bible.prior_disclosures(book, &scene.id, &who)?;
            }
        }
        pin.verify(&source.root)?;
        Ok(Self {
            names: Default::default(),
            hits: None,
            routes: None,
            bible,
            rows,
            scope,
            facts,
            pin,
        })
    }
    fn at(&self, index: usize) -> Option<&Mention> {
        self.rows
            .get(self.rows.partition_point(|r| r.selection[1] <= index))
            .filter(|r| r.selection[0] <= index)
    }
    fn hint(&self, ui: &mut egui::Ui, row: &Mention) {
        match &row.identity {
            Identity::Candidates(ids) => {
                ui.label(format!(
                    "{} possible matches · choose a profile in Outline",
                    ids.len()
                ));
            }
            Identity::Linked(id) => {
                let entry = &self.bible.entries[id];
                ui.strong(format!("{} · @{id}", entry.name));
                let facts = if let Some(route) = &self.pin.route {
                    ui.weak(&route.label);
                    &route.facts
                } else {
                    ui.weak(&self.scope);
                    &self.facts
                };
                if let Some(facts) = facts.get(id) {
                    for fact in facts.iter().take(4) {
                        ui.label(fact);
                    }
                }
            }
        }
    }
}

impl Outline {
    pub(in crate::files) fn story_hover(
        &self,
        output: &egui::text_edit::TextEditOutput,
        revision: Revision,
        page: Option<&qt_novel::page::Page>,
    ) {
        if self.mode != Mode::Story
            || self
                .source
                .as_ref()
                .is_none_or(|s| s.version.revision != revision)
        {
            return;
        }
        let response = &output.response.response;
        if let Some(data) = &self.story
            && let Some(pos) = response.hover_pos()
        {
            let point = pos - output.galley_pos + egui::vec2(output.galley.rect.left(), 0.);
            let cursor = output.galley.cursor_from_pos(point);
            if let Some(row) = data.at(page.map_or(cursor.index.0, |p| p.source(cursor.index.0))) {
                response.clone().on_hover_ui(|ui| data.hint(ui, row));
            }
        }
    }

    pub(super) fn story_list(&mut self, ui: &mut egui::Ui, files: &Files, source: Source) {
        self.history_button(ui, files, &source);
        let Some(data) = &mut self.story else {
            ui.weak("Reading story references…");
            return;
        };
        if data.bible.entries.is_empty() {
            ui.weak(
                "No story profiles yet. You can keep writing or add a profile in the Story bible.",
            );
            return;
        }
        let mut request = None;
        if let Some(route) = &data.pin.route {
            ui.weak(&route.label);
            if ui.small_button("Clear route").clicked() {
                self.route_pin = None;
                data.pin.route = None;
            }
        } else {
            ui.weak(&data.scope);
        }
        if data.pin.branched
            && files.scene_paths.contains_key(&source.path)
            && files.tool(ActionKind::Preview).is_some()
        {
            if ui.small_button("Saved routes at this scene").clicked() {
                request = Some(Request::Route(None));
            }
            if let Some(routes) = &data.routes {
                if routes.is_empty() {
                    ui.weak("Save a visit here in Reader preview first.");
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("story-routes")
                        .max_height(100.)
                        .show(ui, |ui| {
                            for name in routes {
                                if ui.button(name).clicked() {
                                    request = Some(Request::Route(Some(name.clone())));
                                }
                            }
                        });
                }
            }
        }
        if let Some(id) = &self.profile
            && let Some(entry) = data.bible.entries.get(id)
        {
            ui.separator();
            ui.weak("Author profile");
            ui.strong(&entry.name);
            ui.weak(format!("{} · @{id}", entry.kind));
            ui.label(&entry.description);
            if let Some(doc) = files.active()
                && let Some(check) = data.names.show(
                    ui,
                    doc,
                    files,
                    id,
                    &entry.confirmed_aliases,
                    self.pending.is_none(),
                )
            {
                self.start(ui, files, source, Request::Alias(Box::new(check)));
                return;
            }
            if ui.button("Find references").clicked() {
                request = Some(Request::Select(Select::References(id.clone())));
            }
        }
        if self.filter_id.is_some() && ui.small_button("All mentions").clicked() {
            self.filter_id = None;
            data.hits = None;
        }
        if let Some(id) = &self.filter_id
            && data.pin.book.is_some()
        {
            if ui.small_button("Search other saved scenes").clicked() {
                request = Some(Request::Search(id.clone()));
            }
            if let Some(hits) = &data.hits {
                ui.weak(format!(
                    "{} linked references in other saved scenes",
                    hits.len()
                ));
                let height = ui.spacing().interact_size.y.max(26.);
                egui::ScrollArea::vertical()
                    .max_height(150.)
                    .id_salt("saved-scenes")
                    .show_rows(ui, height, hits.len(), |ui, range| {
                        for hit in &hits[range] {
                            let label =
                                format!("{} · {}   {}", hit.path.display(), hit.line, hit.label);
                            if ui
                                .add(egui::Button::selectable(false, label).truncate())
                                .clicked()
                            {
                                let load = Arc::new(Load {
                                    line: None,
                                    jump: None,
                                    require_clean: true,
                                    path: hit.path.clone(),
                                    disk_revision: files
                                        .documents
                                        .get(&hit.path)
                                        .map(Document::disk_revision),
                                });
                                request = Some(Request::Open(load, hit.clone()));
                            }
                        }
                    });
            }
        }
        ui.separator();
        let cursor = files.recovery.cursors.get(&source.path).map_or(0, |p| p[1]);
        let active = data
            .at(cursor)
            .or_else(|| cursor.checked_sub(1).and_then(|index| data.at(index)));
        if let Some(Mention {
            identity: Identity::Linked(id),
            ..
        }) = active
            && ui.button(format!("Go to profile · @{id}")).clicked()
        {
            request = Some(Request::Select(Select::Profile(id.clone())));
        }
        let filtered = self.filter_id.as_ref();
        let rows = data
            .rows
            .iter()
            .filter(|r| {
                filtered.is_none_or(|id| matches!(&r.identity,Identity::Linked(found) if found==id))
            })
            .collect::<Vec<_>>();
        ui.weak(format!(
            "{} {} in this draft",
            rows.len(),
            if filtered.is_some() {
                "linked references"
            } else {
                "mentions"
            }
        ));
        let height = ui.spacing().interact_size.y.max(26.);
        egui::ScrollArea::vertical()
            .id_salt(("mentions", filtered))
            .show_rows(ui, height, rows.len(), |ui, range| {
                let width = (ui.available_width() - 124.).max(24.);
                for i in range {
                    let row = rows[i];
                    ui.push_id(row.bytes.start, |ui| {
                        ui.horizontal(|ui| {
                            let is_active = active.is_some_and(|r| r.bytes == row.bytes);
                            let label = format!("{}   {}", row.line, row.label);
                            if ui
                                .add_sized(
                                    [width, height],
                                    egui::Button::selectable(is_active, label).truncate(),
                                )
                                .on_hover_ui(|ui| data.hint(ui, row))
                                .clicked()
                            {
                                request = Some(Request::Jump(source.version.anchor(row.selection)));
                            }
                            match &row.identity {
                                Identity::Linked(id) => {
                                    if ui.small_button("Go to profile").clicked() {
                                        request =
                                            Some(Request::Select(Select::Profile(id.clone())));
                                    }
                                }
                                Identity::Candidates(ids) => {
                                    ui.menu_button("Candidates", |ui| {
                                        for id in ids.iter() {
                                            let entry = &data.bible.entries[id];
                                            if ui
                                                .button(format!("{} · @{id}", entry.name))
                                                .clicked()
                                            {
                                                request = Some(Request::Select(Select::Profile(
                                                    id.clone(),
                                                )));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            }
                        })
                    });
                }
            });
        if let Some(request) = request {
            self.start(ui, files, source, request);
        }
    }
}

#[derive(Clone)]
pub(super) struct Hit {
    path: PathBuf,
    line: usize,
    label: String,
    pub(super) digest: String,
    pub(super) span: [usize; 2],
}

impl Pin {
    pub(super) fn search(
        &self,
        source: &Source,
        id: &str,
        cancelled: impl Fn() -> bool,
    ) -> anyhow::Result<Vec<Hit>> {
        let book = self
            .book
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No manuscript selected"))?;
        let access = EditorFiles::open(&source.root)?;
        let bible = Bible::parse(access.load("story/notes.json")?.contents)?;
        anyhow::ensure!(
            qt_novel::writer_profile::digest(bible.original()) == self.notebook,
            "Story notebook changed."
        );
        let mut hits = vec![];
        for scene in &book.scenes {
            let path = scene.path();
            if path == source.path {
                continue;
            }
            anyhow::ensure!(!cancelled(), "Search cancelled.");
            let file = access.load(&path)?;
            let digest = qt_novel::writer_profile::digest(&file.contents);
            for row in bible.mentions(&file.contents)? {
                if matches!(row.identity,Identity::Linked(ref found) if found==id) {
                    anyhow::ensure!(
                        hits.len() < 20_000,
                        "More than 20,000 references. Search one draft at a time."
                    );
                    hits.push(Hit {
                        path: path.clone(),
                        line: row.line,
                        label: row.label,
                        digest: digest.clone(),
                        span: row.selection,
                    });
                }
            }
        }
        Ok(hits)
    }
}

pub(super) struct Destination {
    pub(super) load: Arc<Load>,
    pub(super) result: ReadResult,
    pub(super) span: [usize; 2],
}

impl Destination {
    pub(super) fn reveal(self, files: &mut Files) {
        if files.pending_load.is_some() {
            return;
        }
        let path = self.load.path.clone();
        files.pending_load = Some(self.load.clone());
        files.apply(Event::Loaded(self.load, Ok(self.result)));
        if files.selected.as_ref() == Some(&path) {
            files.reveal_open_range(&path, self.span);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notebook_and_route_changes_invalidate_draft_navigation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut docs = Documents::new(root);
        let doc = docs.open(EditorFile {
            path: "draft.md".into(),
            contents: "@kit".into(),
        });
        let mut source = Source {
            root: root.into(),
            path: "draft.md".into(),
            artifact: None,
            version: doc.version(),
        };
        let empty = Data::read(&source, doc.text(), None).unwrap();
        assert!(empty.rows.is_empty() && root.read_dir().unwrap().next().is_none());
        let mut book = Book::create(root, "Draft").unwrap();
        book.add_scene(root, "Dock").unwrap();
        book.add_scene(root, "Crossing").unwrap();
        source.path = book.scenes[1].path();
        let file = root.join("story/notes.json");
        std::fs::write(&file,r#"{"entities":[{"id":"kit","name":"Kit","kind":"character"}],"notes":[{"subject_id":"kit","state":"approved","claim":"Left home","reader_at":["scene-001"],"sources":[{"scene":"scene-001"}]}]}"#).unwrap();
        let book = Arc::new(book);
        let linear = Data::read(&source, doc.text(), Some(book.clone())).unwrap();
        assert_eq!(linear.facts["kit"].len(), 1);
        let first = root.join(book.scenes[0].path());
        std::fs::write(&first, "🌊 @kit and Kit in `@kit`").unwrap();
        let hits = linear.pin.search(&source, "kit", || false).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].span, [2, 6]);
        std::fs::write(&first, "🌊 @kim and Kit in `@kit`").unwrap();
        assert!(
            read_target(
                &EditorFiles::open(root).unwrap(),
                &qt_core::config::AgentHome::new(root.join("home")),
                &hits[0].path,
                Some(hits[0].digest.clone())
            )
            .is_err()
        );
        let mut structure = StoryStructure::default();
        structure.set_entry("scene-001");
        structure.save(root).unwrap();
        assert!(linear.pin.verify(root).is_err());
        let branched = Data::read(&source, doc.text(), Some(book)).unwrap();
        assert!(branched.facts.is_empty());
        std::fs::write(file, "{}").unwrap();
        assert!(branched.pin.verify(root).is_err());
    }
}
