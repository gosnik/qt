//! Companion tabs follow the active activity without changing assistant authority.
use super::*;

// Project-local presentation state. Never attach this to a conversation or
// let a pinned reference retarget a selection review or an edit.
pub(super) struct ContextPin {
    pub(super) path: PathBuf,
    selection: Option<[usize; 2]>,
    revision: Option<std::sync::Weak<()>>,
    scene: Option<(std::sync::Weak<qt_novel::Book>, qt_novel::Scene)>,
}

impl ContextPin {
    // Restoring a path must never restore a stale selection or read a file.
    pub(super) fn restore(path: PathBuf) -> Option<Self> {
        trail::relative(&path).then_some(Self {
            path,
            selection: None,
            revision: None,
            scene: None,
        })
    }
}

impl Viewer<'_> {
    fn pin_control(&mut self, ui: &mut egui::Ui) {
        if self.activities.pin.is_some() {
            if ui.button("Unpin").on_hover_text("Follow the active document").clicked() {
                self.activities.pin = None;
            }
        } else if self.twine.is_none() && self.inspection.is_none() && !self.activities.is_robot()
            && let Some(path) = self.files.selected_path()
            && let Some(doc) = self.files.open_documents().get(&path)
            && ui.button("Pin").on_hover_text("Keep this document in Context only. Chat and Review still follow the active work.").clicked()
        {
            let scene = if self.activities.is_novel()
                && let Some(scene) = self.files.selected_scene()
                && let Some((_, book)) = self.files.manuscript()
            {
                Some((Arc::downgrade(&book), scene))
            } else {
                None
            };
            self.activities.pin = Some(ContextPin {
                path, selection: self.files.atlas_selection().filter(|[a,b]| a != b),
                revision: Some(doc.revision_marker()), scene,
            });
        }
    }

    fn scene_context(files: &mut Files, ui: &mut egui::Ui, scene: &qt_novel::Scene) {
        ui.strong(&scene.title);
        files.scene_notes(ui, scene);
        if !scene.summary.is_empty() {
            ui.label(&scene.summary);
        }
        if !scene.pov.is_empty() {
            ui.label(format!("Point of view · {}", scene.pov));
        }
        if !scene.location.is_empty() {
            ui.label(format!("Location · {}", scene.location));
        }
        if scene.day != 0 {
            ui.label(format!("Story time · Day {}", scene.day));
        }
        if !scene.status.is_empty() {
            ui.label(format!("Status · {}", scene.status));
        }
    }

    pub(super) fn companion_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (index, label) in ["Context", "Chat", "Review"].into_iter().enumerate() {
                ui.selectable_value(&mut self.activities.companion, index, label);
            }
            if self.activities.companion == 0 {
                self.pin_control(ui);
            }
        });
        ui.separator();
        if let Some(title) = &self.twine {
            ui.strong(title);
            ui.weak("Unsaved passages are not added to Chat automatically. Check the proposed context before sending.");
            ui.separator();
        }
        let activity = self.activities.current().clone();
        match self.activities.companion {
            0 => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(pin) = &self.activities.pin {
                        ui.strong(format!("Pinned · {}", pin.path.display()));
                        if pin.revision.is_none() {
                            if self.files.open_documents().get(&pin.path).is_some() {
                                if self.activities.is_novel()
                                    && let Some((_, book)) = self.files.manuscript()
                                    && let Some(scene) = book.scenes.iter().find(|scene| scene.path() == pin.path)
                                {
                                    Self::scene_context(self.files, ui, scene);
                                } else {
                                    ui.weak("Document pinned · no selection restored");
                                }
                            } else if ui.button("Open pinned document").clicked() {
                                self.files.open_source(pin.path.clone());
                            }
                        } else if pin.revision.as_ref().is_some_and(|revision| revision.upgrade().is_none()) {
                            ui.weak("Selection changed or document closed. Unpin to follow the current text.");
                        } else {
                            if let Some([a,b]) = pin.selection {
                                ui.label(format!("Selection · {}–{}", a.min(b), a.max(b)));
                            }
                            if let Some((source, scene)) = &pin.scene {
                                if source.upgrade().is_some_and(|old| self.files.manuscript().is_some_and(|(_, current)| Arc::ptr_eq(&old, &current))) {
                                    Self::scene_context(self.files, ui, scene);
                                } else {
                                    ui.weak("Manuscript changed. Unpin to refresh the scene.");
                                }
                            }
                        }
                        ui.weak("Only Context is pinned. Chat and Review follow the active work.");
                        ui.separator();
                        self.assistant_scope(ui);
                        return;
                    }
                    if self.twine.is_some() {
                        self.assistant_scope(ui);
                        return;
                    }
                    if let Some((key, kind)) = &self.inspection && !self.remote {
                        let fixed = key.strip_prefix("plugin:").and_then(|id| self.registration.views.iter().find(|v| v.id == id))
                            .map(|v| match v.source {
                                Source::Story => qt_runtime::workspace_graph::Domain::Story,
                                Source::Calls => qt_runtime::workspace_graph::Domain::Calls,
                            });
                        self.views.show_named(key.clone(), *kind, self.saved, self.activities.is_novel(), |model, sources| {
                            match model {
                                crate::views::Model::Graph(graph) => graph.inspect(ui, sources, self.runtime, self.files, fixed),
                                crate::views::Model::Scenes(board) => {
                                    if let Some(scene) = board.inspect(*kind, ui, self.files) {
                                        Self::scene_context(self.files, ui, &scene);
                                    } else if self.files.manuscript().is_none() {
                                        ui.weak("Add a draft to the manuscript to start planning.");
                                    }
                                }
                                _ => { ui.weak("View unavailable."); }
                            }
                        });
                        ui.separator();
                        self.assistant_scope(ui);
                        return;
                    }
                    if !self.remote {
                        self.activities
                            .destination_button(ui, self.registration, |a| {
                                a.inspector_view.as_deref()
                            });
                    }
                    if self.activities.is_novel() && !self.remote {
                        self.thread.chat.margin_ui(ui, self.files);
                    } else {
                        ui.strong(&activity.title);
                    }
                    if self.activities.is_robot() {
                        self.package_arm.context(ui);
                    } else if self.activities.is_novel() {
                        if let Some(scene) = self.files.selected_scene() {
                            Self::scene_context(self.files, ui, &scene);
                        } else {
                            self.document_context(ui);
                        }
                    } else {
                        self.document_context(ui);
                    }
                    if self.activities.is_novel() {
                        self.files.story_button(ui);
                    } else if !self.activities.is_robot() && !activity.context.is_empty() {
                        ui.weak(activity.context.join(" · "));
                    }
                    ui.separator();
                    self.assistant_scope(ui);
                });
            }
            1 => {
                // Selecting a project or inspecting a preview does not read its chat.
                self.thread.unread = false;
                ui.push_id(&self.thread.id, |ui| {
                    self.thread.chat.ui(
                        ui,
                        (!self.remote).then_some(self.files),
                        self.busy,
                        self.twine.is_none(),
                    )
                });
            }
            _ => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.strong(&activity.review);
                    self.assistant_scope(ui);
                    ui.separator();
                    if self.twine.is_some(){self.thread.chat.review_ui(ui);} else if self.activities.is_robot() {
                        self.package_arm.review(ui);
                    } else if self.activities.is_novel() {
                        if !self.remote {
                            self.thread.chat.excerpt_ui(ui, self.files);
                        }
                        ui.weak("Selection review prepares an editable draft. Sending and applying changes remain explicit actions.");
                        self.thread.chat.review_ui(ui);
                    } else {
                        self.document_context(ui);
                        ui.weak("Review proposed changes from this conversation before approving them.");
                        self.thread.chat.review_ui(ui);
                    }
                });
            }
        }
    }

    pub(super) fn pending_reviews(&mut self, ui: &mut egui::Ui) {
        let engine = self.runtime.engine();
        let queue = engine.mutation_queue();
        let pending = queue.review_items();
        ui.strong(format!("Pending approvals ({})", pending.len()));
        ui.weak(self.root.display().to_string());
        if engine.mutation_policy() == qt_core::tools::MutationPolicy::Execute {
            ui.weak("Changes run immediately. Start with queued mutations to review them first.");
        }
        for (id, kind) in pending {
            ui.push_id(&id, |ui| {
                let Some(session) = queue.session(&id) else {
                    ui.label(format!("{kind:?} · {id} · Unknown thread"));
                    return;
                };
                let title = self
                    .rows
                    .iter()
                    .find(|(s, _)| s == &session)
                    .map(|(_, name)| name.as_str())
                    .unwrap_or("Thread");
                ui.horizontal_wrapped(|ui| {
                    ui.strong(title);
                    ui.weak(format!("{kind:?} · {id}"));
                    if ui.button("Review").on_hover_text(&session).clicked() {
                        *self.action = Some(Action::Review(session, id.clone()));
                    }
                });
            });
        }
        ui.separator();
    }

    fn document_context(&self, ui: &mut egui::Ui) {
        if let Some(path) = self.files.selected_path() {
            ui.strong(path.display().to_string());
            if let Some(doc) = self.files.open_documents().get(&path) {
                ui.weak(if doc.dirty() {
                    "Unsaved changes"
                } else {
                    "Saved file"
                });
            }
            if let Some([a, b]) = self.files.atlas_selection()
                && a != b
            {
                ui.label(format!("Selection · {}–{}", a.min(b), a.max(b)));
            }
        } else {
            ui.weak("Open a document to see its context.");
        }
    }

    fn assistant_scope(&self, ui: &mut egui::Ui) {
        if !self.remote {
            self.files.assistant_profile(ui, self.busy);
        } else {
            ui.weak("Remote project · assistant scope is managed by the workspace.");
        }
        ui.weak("Chat uses the active conversation and its existing history. Review the attached scope before sending.");
    }
}
