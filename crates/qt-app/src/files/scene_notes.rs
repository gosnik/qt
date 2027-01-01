//! Author-only scene context. Use notebook visibility rules, never infer
//! knowledge from mentions in prose or expose a future resolution.
use super::*;

#[derive(Default)]
pub(super) struct Notes {
    source: Option<(String, Option<(Revision, Revision)>)>,
    book: Option<Arc<qt_novel::Book>>,
    pending: Option<Receiver<Result<Summary, String>>>,
    result: Option<Result<Summary, String>>,
}
struct Summary {
    people: Vec<(String, Vec<qt_novel::KnowledgeFact>)>,
    threads: Vec<String>,
}

impl Files {
    pub(crate) fn scene_notes(&mut self, ui: &mut egui::Ui, scene: &qt_novel::Scene) {
        if self.tool(ActionKind::StoryBible).is_none() {
            return;
        }
        let (Some(book), Some(access)) = (self.novel.clone(), self.access.clone()) else {
            return;
        };
        let open = self.documents.get(Path::new("story/notes.json"));
        let source = (scene.id.clone(), open.map(|d| (d.session(), d.revision())));
        if self.notes.source.as_ref() != Some(&source)
            || !self
                .notes
                .book
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &book))
        {
            let (tx, rx) = async_channel::bounded(1);
            self.notes = Notes {
                source: Some(source),
                book: Some(book.clone()),
                pending: Some(rx),
                result: None,
            };
            let draft = open.map(|doc| doc.text().to_owned());
            let scene = scene.clone();
            let authorize =
                crate::manuscript::authorize(&self.engine, &self.binding, ActionKind::StoryBible);
            let ctx = ui.ctx().clone();
            self.engine.spawn(async move {
                let value = tokio::task::spawn_blocking(move || {
                    let _lease = authorize()?;
                    let text = match draft {
                        Some(t) => t,
                        None => {
                            access
                                .load("story/notes.json")
                                .map_err(|e| e.to_string())?
                                .contents
                        }
                    };
                    let bible = qt_novel::Bible::parse(text).map_err(|e| e.to_string())?;
                    let threads = bible
                        .open_threads(&book, &scene.id)
                        .map_err(|e| e.to_string())?;
                    let mut people = vec![];
                    for entry in bible.entries.values().filter(|e| {
                        e.kind == "character"
                            && (e.name.eq_ignore_ascii_case(&scene.pov)
                                || e.sources.iter().any(|s| s.scene == scene.id))
                    }) {
                        let facts = bible
                            .knowledge(&book, &entry.id, &scene.id)
                            .map_err(|e| e.to_string())?;
                        people.push((entry.name.clone(), facts));
                    }
                    Ok(Summary { people, threads })
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                let _ = tx.try_send(value);
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.notes.pending
            && let Ok(summary) = rx.try_recv()
        {
            self.notes.result = Some(summary);
            self.notes.pending = None;
        }
        match &self.notes.result {
            Some(Ok(summary)) => {
                if !summary.people.is_empty() {
                    ui.weak("People linked to this scene");
                }
                for (name, facts) in &summary.people {
                    ui.collapsing(format!("{name} · what they know"), |ui| {
                        if facts.is_empty() {
                            ui.weak("No approved knowledge recorded yet.");
                        }
                        for fact in facts {
                            ui.label(&fact.text)
                                .on_hover_text(format!("Learned in {}", fact.learned));
                        }
                    });
                }
                if !summary.threads.is_empty() {
                    ui.strong("Still unresolved");
                }
                for title in &summary.threads {
                    ui.label(title);
                }
            }
            Some(Err(error)) => {
                ui.weak("Scene notes unavailable").on_hover_text(error);
            }
            None => {
                ui.spinner();
            }
        }
        if ui.small_button("Refresh scene notes").clicked() {
            self.notes = Default::default();
            ui.ctx().request_repaint();
        }
    }
}
