use super::*;
use qt_novel::{Choice, ChoiceRules, StoryStructure};
use std::sync::Arc;
mod board;
pub(in crate::workspace::editor) use board::Board;

fn parse_flags(value: &str) -> std::collections::BTreeSet<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Workspace {
    pub(super) fn story_graph(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.current_scene() else {
            window_scene_warning(w, cx);
            return;
        };
        let id = scene.id.clone();
        self.pick(
            "Story graph actions",
            [
                ("entry", "Set current scene as entry"),
                ("add", "Add named choice from current scene"),
                ("remove", "Remove a named choice from current scene"),
                ("discover", "Set discoveries in the current scene"),
                ("ending", "Toggle current scene as an ending"),
                ("report", "Inspect routes and diagnostics"),
            ]
            .into_iter()
            .map(|(value, label)| PickerItem::new(value, label))
            .collect(),
            move |this, action, w, cx| match action.as_str() {
                "entry" => this.set_graph_entry(id.clone(), w, cx),
                "add" => this.choice_form(id.clone(), None, w, cx),
                "remove" => this.remove_graph_choice(id.clone(), w, cx),
                "discover" => this.discovery_form(id.clone(), w, cx),
                "ending" => this.toggle_graph_ending(id.clone(), w, cx),
                "report" => this.show_graph_report(w, cx),
                _ => {}
            },
            w,
            cx,
        );
    }

    fn update_graph(
        &mut self,
        source: String,
        edit: impl FnOnce(&Book, &mut StoryStructure, &str) -> Result<&'static str> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expected = match &self.editor.novel.report {
            Some(BookReport::Graph(board)) => Some(board.graph.clone()),
            _ => None,
        };
        self.book_job(
            move |root| {
                let book = Book::load(root)?;
                scene_index(&book, &source)?;
                let mut graph = StoryStructure::load(root)?.unwrap_or_default();
                ensure!(
                    expected.as_deref().is_none_or(|g| g == &graph),
                    "Story graph changed on disk. Refresh before editing."
                );
                let message = edit(&book, &mut graph, &source)?;
                graph.save(root)?;
                Ok(message.into())
            },
            false,
            w,
            cx,
        )
    }

    fn set_graph_entry(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        self.update_graph(
            id,
            |_, graph, id| {
                graph.set_entry(id);
                Ok("Story graph entry set")
            },
            w,
            cx,
        )
    }

    fn toggle_graph_ending(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        self.update_graph(
            id,
            |_, graph, id| {
                Ok(if graph.toggle_ending(id)? {
                    "Scene marked as an ending"
                } else {
                    "Scene is no longer an ending"
                })
            },
            w,
            cx,
        )
    }

    fn discovery_form(&self, source: String, w: &mut Window, cx: &mut Context<Self>) {
        if !self.require_saved(w, cx) {
            return;
        }
        let key = source.clone();
        self.editor_job(
            move |root| {
                Ok(StoryStructure::load(&root)?
                    .unwrap_or_default()
                    .discoveries
                    .remove(&key)
                    .unwrap_or_default())
            },
            move |this, result, w, cx| {
                let old = match result {
                    Ok(old) => old,
                    Err(e) => return editor_error("Loading discoveries", &e, w, cx),
                };
                let initial = old.iter().cloned().collect::<Vec<_>>().join(", ");
                this.form(
                    "Discoveries on arrival (comma-separated IDs)",
                    vec![("Discoveries", initial)],
                    move |this, v, w, cx| {
                        let expected = old.clone();
                        this.update_graph(
                            source.clone(),
                            move |_, graph, id| {
                                ensure!(
                                    graph.discoveries.get(id).cloned().unwrap_or_default()
                                        == expected,
                                    "Discoveries changed on disk. Reopen the scene."
                                );
                                let flags = parse_flags(&v[0]);
                                if flags.is_empty() {
                                    graph.discoveries.remove(id);
                                } else {
                                    graph.discoveries.insert(id.to_owned(), flags);
                                }
                                Ok("Discoveries updated")
                            },
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    fn choice_form(
        &self,
        source: String,
        previous: Option<Choice>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = self.editor.novel.book.as_ref() else {
            return;
        };
        let items = book
            .scenes
            .iter()
            .map(|scene| {
                PickerItem::new(scene.id.clone(), scene.title.clone())
                    .detail(scene.id.clone())
                    .current(previous.as_ref().is_some_and(|c| c.to == scene.id))
            })
            .collect();
        self.pick(
            "Choice destination",
            items,
            move |this, target, w, cx| {
                let source = source.clone();
                let previous = previous.clone();
                let label = previous
                    .as_ref()
                    .map(|c| c.label.clone())
                    .unwrap_or_default();
                let rules = previous
                    .as_ref()
                    .map(|c| c.rules.clone())
                    .unwrap_or_default();
                let flags = |set: &std::collections::BTreeSet<String>| {
                    set.iter().cloned().collect::<Vec<_>>().join(", ")
                };
                this.form(
                    "Choice rules · use IDs or ada>ben=trust, separated by commas",
                    vec![
                        ("Choice", label),
                        (
                            "Requires",
                            previous
                                .as_ref()
                                .map(|c| flags(&c.requires))
                                .unwrap_or_default(),
                        ),
                        ("Forbids", flags(&rules.forbids)),
                        (
                            "Needs relation",
                            ChoiceRules::pairs(&rules.requires_relationships),
                        ),
                        ("Grant", flags(&rules.grant)),
                        ("Remove", flags(&rules.remove)),
                        ("Set relation", ChoiceRules::pairs(&rules.relationships)),
                    ],
                    move |this, values, w, cx| {
                        let target = target.clone();
                        let previous = previous.clone();
                        this.update_graph(
                            source.clone(),
                            move |book, graph, source| {
                                scene_index(book, &target)?;
                                if let Some(old) = previous {
                                    graph.edit_choice(source, &old, &values[0], &target)?;
                                } else {
                                    graph.add_choice(source, values[0].clone(), target)?;
                                }
                                let choice = graph
                                    .choices
                                    .get_mut(source)
                                    .and_then(|choices| {
                                        choices.iter_mut().find(|c| c.label == values[0].trim())
                                    })
                                    .ok_or_else(|| anyhow::anyhow!("Missing choice"))?;
                                choice.requires = parse_flags(&values[1]);
                                choice.rules = ChoiceRules {
                                    forbids: parse_flags(&values[2]),
                                    requires_relationships: ChoiceRules::parse_relationships(
                                        &values[3],
                                    )?,
                                    grant: parse_flags(&values[4]),
                                    remove: parse_flags(&values[5]),
                                    relationships: ChoiceRules::parse_relationships(&values[6])?,
                                };
                                choice.rules.validate(&choice.requires)?;
                                Ok("Story choice saved")
                            },
                            w,
                            cx,
                        )
                    },
                    w,
                    cx,
                )
            },
            w,
            cx,
        )
    }

    fn delete_choice(
        &mut self,
        source: String,
        choice: Choice,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_graph(
            source,
            move |_, graph, source| {
                let removed = graph.remove_choice(source, &choice.label)?;
                ensure!(
                    removed == choice,
                    "This choice changed on disk. Select it again."
                );
                Ok("Story choice removed")
            },
            w,
            cx,
        )
    }

    fn remove_graph_choice(&self, source: String, w: &mut Window, cx: &mut Context<Self>) {
        if !self.require_saved(w, cx) {
            return;
        }
        let key = source.clone();
        self.editor_job(
            move |root| {
                Ok(StoryStructure::load(&root)?
                    .unwrap_or_default()
                    .choices
                    .remove(&key)
                    .unwrap_or_default())
            },
            move |this, result, w, cx| match result {
                Ok(choices) if choices.is_empty() => {
                    w.push_notification(
                        Notification::warning("The current scene has no choices."),
                        cx,
                    );
                }
                Ok(choices) => this.pick(
                    "Remove choice",
                    choices
                        .iter()
                        .map(|c| {
                            PickerItem::new(c.label.clone(), format!("{} → {}", c.label, c.to))
                        })
                        .collect(),
                    move |this, label, w, cx| {
                        if let Some(choice) = choices.iter().find(|c| c.label == label) {
                            this.delete_choice(source.clone(), choice.clone(), w, cx)
                        }
                    },
                    w,
                    cx,
                ),
                Err(err) => editor_error("Could not inspect story graph", &err, w, cx),
            },
            w,
            cx,
        )
    }

    fn show_graph_report(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.show_report(
            |root| {
                let book = Book::load(root)?;
                Ok(match StoryStructure::load(root)? {
                    Some(graph) => graph.report(&book),
                    None => format!(
                        "Story graph — {}\n\nThis book is linear. No story graph has been saved.",
                        book.title
                    ),
                })
            },
            w,
            cx,
        )
    }
}
