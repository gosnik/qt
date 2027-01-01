use super::*;

#[derive(Default)]
pub(super) struct Navigator {
    tab: Tab,
    world_source: Option<(PathBuf, Option<(Revision, Revision)>)>,
    world_pending: Option<Receiver<Result<Vec<WorldCard>, String>>>,
    world: Option<Result<Vec<WorldCard>, String>>,
}

struct WorldCard {
    name: String,
    kind: String,
    description: String,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Tab {
    #[default]
    Story,
    World,
    Narrative,
    Files,
}

impl Navigator {
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, files: &mut Files, writing: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = 4.;
            for (tab, label) in [
                (Tab::Story, "Story"),
                (Tab::World, "World"),
                (Tab::Narrative, "Narrative"),
                (Tab::Files, "Files"),
            ] {
                if ui.selectable_label(self.tab == tab, label).clicked() {
                    self.tab = tab;
                }
            }
        });
        let filter = ui
            .add(egui::TextEdit::singleline(&mut files.filter).hint_text("Find a scene or file…"));
        if files.keyboard_target == Some(crate::layouts::Pane::Explorer) {
            filter.request_focus();
            files.keyboard_target = None;
        }
        ui.separator();
        match self.tab {
            Tab::Story => self.story(ui, files, writing),
            Tab::World => self.world(ui, files),
            Tab::Narrative => {
                ui.strong("Branching story");
                if files.tool(ActionKind::Publishing).is_some() {
                    if ui
                        .button("Twine · Passage map")
                        .on_hover_text("Open the SugarCube and Harlowe workspace")
                        .clicked()
                    {
                        files.request_twine = true;
                    }
                    ui.weak("Open a story, then choose Passage map to edit its nodes.");
                } else if ui.button("Add writing tools for Twine…").clicked() {
                    files.manage_packages = true;
                }
                ui.separator();
                ui.weak("Manuscript order");
                if let Some(book) = files.novel.clone() {
                    ui.label(&book.title);
                    for scene in &book.scenes {
                        let mut details = Vec::new();
                        if !scene.pov.is_empty() {
                            details.push(format!("POV: {}", scene.pov));
                        }
                        if !scene.location.is_empty() {
                            details.push(format!("Location: {}", scene.location));
                        }
                        if scene.day != 0 {
                            details.push(format!("Day {}", scene.day));
                        }
                        if !scene.status.is_empty() {
                            details.push(scene.status.clone());
                        }
                        let label = if details.is_empty() {
                            format!("{} · {}", scene.chapter, scene.title)
                        } else {
                            format!(
                                "{} · {} — {}",
                                scene.chapter,
                                scene.title,
                                details.join(" · ")
                            )
                        };
                        if ui
                            .selectable_label(files.selected.as_ref() == Some(&scene.path()), label)
                            .clicked()
                        {
                            files.revisit(&scene.path());
                        }
                        if !scene.summary.is_empty() {
                            ui.small(&scene.summary);
                        }
                    }
                } else {
                    ui.weak("Open a draft and choose Add to manuscript.");
                }
            }
            Tab::Files => {
                files.tree(ui, Path::new(""), 0);
            }
        }
    }

    fn story(&self, ui: &mut egui::Ui, files: &mut Files, writing: bool) {
        if files.novel.is_some() {
            files.novel_controls(ui);
            if let Some(path) = files.selected.clone()
                && is_markdown(&path)
                && files.selected_scene().is_none()
            {
                files.scene_action(ui);
            }
        } else {
            files.tree(ui, Path::new(""), 0);
            if files.selected.as_ref().is_some_and(|p| is_markdown(p)) && writing {
                files.scene_action(ui);
            }
        }
    }

    fn world(&mut self, ui: &mut egui::Ui, files: &mut Files) {
        let notes = PathBuf::from("story/notes.json");
        let Some(root) = files.root.clone() else {
            ui.weak("Open a project to see its characters and places.");
            return;
        };
        let open = files.documents.get(&notes);
        let source = (root, open.map(|doc| (doc.session(), doc.revision())));
        let refresh = ui
            .horizontal(|ui| {
                ui.strong("World");
                ui.small_button("Refresh").clicked()
            })
            .inner;
        if refresh || self.world_source.as_ref() != Some(&source) {
            self.world_source = Some(source);
            self.world = None;
            self.world_pending = None;
        }
        if self.world.is_none() && self.world_pending.is_none() {
            let Some(access) = files.access.clone() else {
                ui.weak("Waiting for project access.");
                self.world_source = None;
                return;
            };
            // Open buffers take precedence over disk, including unsaved edits.
            let text = open.map(|doc| doc.text().to_owned());
            let (tx, rx) = async_channel::bounded(1);
            self.world_pending = Some(rx);
            let ctx = ui.ctx().clone();
            files.engine.spawn(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let text = match text {
                        Some(text) => text,
                        None => {
                            access
                                .load("story/notes.json")
                                .map_err(|e| e.to_string())?
                                .contents
                        }
                    };
                    let bible = qt_novel::Bible::parse(text).map_err(|e| format!("{e:#}"))?;
                    Ok(bible
                        .entries
                        .into_values()
                        .filter(|entry| matches!(entry.kind.as_str(), "character" | "location"))
                        .map(|entry| WorldCard {
                            name: entry.name,
                            kind: entry.kind,
                            description: entry.description,
                        })
                        .collect())
                })
                .await
                .unwrap_or_else(|e| Err(format!("World reader stopped: {e}")));
                let _ = tx.try_send(result);
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.world_pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.world = Some(result);
                    self.world_pending = None;
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.weak("Loading characters and places…");
                    return;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.world_pending = None;
                    self.world = Some(Err("World reader stopped. Refresh to try again.".into()));
                }
            }
        }
        match &self.world {
            Some(Ok(cards)) => {
                if ui.small_button("Open story bible").clicked() {
                    files.revisit(&notes);
                }
                let filter = files.filter.to_lowercase();
                for (kind, label) in [("character", "Characters"), ("location", "Places")] {
                    ui.add_space(8.);
                    ui.strong(label);
                    let mut count = 0;
                    for card in cards.iter().filter(|c| {
                        c.kind == kind
                            && (filter.is_empty()
                                || c.name.to_lowercase().contains(&filter)
                                || c.description.to_lowercase().contains(&filter))
                    }) {
                        count += 1;
                        ui.group(|ui| {
                            ui.strong(&card.name);
                            if !card.description.is_empty() {
                                ui.label(&card.description);
                            }
                            if let Some(book) = files.novel.clone() {
                                for scene in book.scenes.iter().filter(|s| {
                                    let name = if kind == "character" {
                                        &s.pov
                                    } else {
                                        &s.location
                                    };
                                    name.eq_ignore_ascii_case(&card.name)
                                }) {
                                    if ui.small_button(&scene.title).clicked() {
                                        files.revisit(&scene.path());
                                    }
                                }
                            }
                        });
                    }
                    if count == 0 {
                        ui.weak("No matching entries.");
                    }
                }
            }
            Some(Err(error)) => {
                ui.weak("Story bible unavailable.");
                ui.collapsing("Details", |ui| ui.label(error));
            }
            None => {}
        }
    }
}
