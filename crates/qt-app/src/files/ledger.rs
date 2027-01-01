//! Author-only proposal review in the Story Memory dock. Neither loading
//! nor selecting evidence submits prose or edits the story notebook.
mod continuity;
mod history;
use super::*;
use anyhow::{Context, Result};
use qt_novel::{Snapshot, story_ledger::Comparison};
use qt_novel::{
    story_context::Source,
    story_ledger::{self, Audience, Change, Review, Status},
    writer_profile::digest,
};

#[derive(Clone)]
struct Draft {
    change: Change,
    excerpt: String,
    evidence: Option<story_ledger::Reference>,
}

struct Queue {
    compared: Arc<Comparison>,
    binding: Option<UiBinding>,
    current: usize,
    staged: std::collections::BTreeMap<usize, Draft>,
}

enum Output {
    History(Arc<Review>, story_ledger::RevisionImpact),
    Versions(Vec<Snapshot>),
    Compared(Arc<Comparison>, Option<Box<UiBinding>>),
    Reviewed(Arc<Review>),
}

enum Job {
    History(usize, usize),
    Versions,
    Compare(Snapshot, String),
    StageEdits(
        Arc<Comparison>,
        Vec<(Change, Option<story_ledger::Reference>)>,
    ),
    Load,
    Stage(Box<Draft>),
    Decide(usize, Status),
}

#[derive(Default)]
pub(super) struct LedgerPanel {
    jump: Option<continuity::Jump>,
    review: Option<Arc<Review>>,
    history: Option<history::History>,
    draft: Option<Draft>,
    pending: Option<Receiver<Result<Output>>>,
    versions: Option<Vec<Snapshot>>,
    queue: Option<Queue>,
    comparing: bool,
    notice: String,
    pub(super) invalidated: bool,
}

fn character_picker(ui: &mut egui::Ui, review: &Review, id: &mut String) {
    egui::ComboBox::from_id_salt("ledger-character")
        .selected_text(if id.is_empty() {
            "Choose character"
        } else {
            id.as_str()
        })
        .show_ui(ui, |ui| {
            for (key, name) in review.characters() {
                ui.selectable_value(id, format!("@{key}"), format!("{name} · @{key}"));
            }
        });
}

impl LedgerPanel {
    pub(super) fn can_curate(&self) -> bool {
        self.pending.is_none()
            && self.draft.is_none()
            && self.history.is_none()
            && self.queue.is_none()
            && self.versions.is_none()
            && self.jump.is_none()
    }

    /// Prepare an editable, private proposal from a reviewed extraction. Nothing
    /// is staged until the author supplies a property and explicitly stages it.
    pub(super) fn curate(
        &mut self,
        files: &Files,
        note: &qt_novel::story_context::EditorialNote,
        review: Arc<Review>,
    ) -> Result<()> {
        use qt_novel::story_context::ProposalKind;
        anyhow::ensure!(self.can_curate(), "Finish the current memory review first.");
        anyhow::ensure!(
            matches!(note.kind, Some(ProposalKind::Speaker | ProposalKind::Event))
                && !note.quote.trim().is_empty()
                && note.quote.len() <= 1024
                && !note.advice.trim().is_empty()
                && note.advice.len() <= 4096,
            "Choose a bounded speaker or event proposal."
        );
        let doc = files.active().context("Open the saved scene first.")?;
        let scene = files
            .selected_scene()
            .context("Choose a manuscript scene.")?;
        anyhow::ensure!(
            files.selected.as_ref() == Some(&scene.path())
                && !doc.dirty()
                && !doc.saving()
                && !doc.conflict(),
            "Save and open the exact source scene first."
        );
        let span = note.span.context("Choose a unique source quote.")?;
        // Extraction requires a unique quote within the reviewed selection.
        // A second occurrence elsewhere in the scene is not ambiguous.
        anyhow::ensure!(
            span[0].checked_add(note.quote.chars().count()) == Some(span[1])
                && files.excerpt_at(span) == Some(note.quote.as_str()),
            "The source quote changed at the reviewed position."
        );
        self.review = Some(review);
        self.draft = Some(Draft {
            change: Change {
                property: String::new(),
                value: note.advice.trim().into(),
                audience: Audience::Author,
                day: scene.day,
                reveal: scene.id.clone(),
                scene: scene.id,
                span,
                revision: digest(doc.text()),
            },
            excerpt: note.quote.clone(),
            evidence: None,
        });
        self.notice.clear();
        Ok(())
    }

    pub(super) fn character_picker(&self, ui: &mut egui::Ui, id: &mut String) {
        if let Some(review) = &self.review
            && !review.characters().is_empty()
        {
            character_picker(ui, review, id);
        }
    }

    fn run(&mut self, files: &Files, job: Job) {
        let Some(book) = files.novel.clone() else {
            return;
        };
        let reservation = if matches!(job, Job::Load | Job::Versions | Job::History(..)) {
            None
        } else {
            let Some(permit) = files.reserve_version() else {
                self.notice = "Save open changes before updating memory.".into();
                return;
            };
            Some(permit)
        };
        self.comparing = matches!(job, Job::Versions | Job::Compare(..));
        let binding = if matches!(job, Job::StageEdits(..)) {
            self.queue.as_ref().and_then(|q| q.binding.clone())
        } else {
            files.binding.clone()
        };
        let check = crate::manuscript::authorize(&files.engine, &binding, ActionKind::StoryContext);
        let root = files.engine.cwd().to_owned();
        let expected = self.review.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.invalidated = true;
        self.pending = Some(rx);
        self.notice.clear();
        files.engine.spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let lease = check().map_err(anyhow::Error::msg)?;
                let needs_versions = match &job {
                    Job::Versions | Job::Compare(..) | Job::StageEdits(..) => true,
                    Job::Decide(id, Status::Approved) => expected.as_ref().is_some_and(|r| {
                        r.items().iter().any(|item| {
                            item.id == *id && item.proposal.compared_version().is_some()
                        })
                    }),
                    _ => false,
                };
                if needs_versions {
                    lease.require(ActionKind::Versions)?;
                }
                let _reservation = reservation;
                let review = match job {
                    Job::History(from, to) => {
                        let (review, impact) =
                            expected.context("Load memory first")?.compare_in_scope(
                                &root,
                                &book,
                                from,
                                to,
                                [
                                    ActionKind::Preview,
                                    ActionKind::Branches,
                                    ActionKind::StoryBible,
                                ]
                                .into_iter()
                                .all(|kind| lease.require(kind).is_ok()),
                            )?;
                        return Ok(Output::History(Arc::new(review), impact));
                    }
                    Job::Versions => {
                        let mut versions = qt_novel::Book::list_snapshots(&root)?;
                        versions.sort_by(|a, b| b.created_at.cmp(&a.created_at));
                        return Ok(Output::Versions(versions));
                    }
                    Job::Compare(version, scene) => {
                        let compared = Comparison::load(&root, &book, &version, &scene)?;
                        return Ok(Output::Compared(Arc::new(compared), binding.map(Box::new)));
                    }
                    Job::StageEdits(compared, changes) => expected
                        .context("Load memory first")?
                        .stage_passages(&root, &book, &compared, changes),
                    Job::Load => story_ledger::open(&root, &book),
                    Job::Stage(draft) => {
                        expected.context("Load memory first")?.stage_with_reference(
                            &root,
                            &book,
                            draft.change,
                            &draft.excerpt,
                            draft.evidence,
                        )
                    }
                    Job::Decide(id, status) => expected
                        .context("Load memory first")?
                        .decide(&root, &book, id, status),
                }?;
                Ok(Output::Reviewed(Arc::new(review)))
            })
            .await
            .unwrap_or_else(|e| Err(e.into()));
            let _ = tx.send(result).await;
        });
    }

    fn select(&mut self, files: &Files) -> Result<()> {
        let doc = files.active().context("Open a saved scene.")?;
        anyhow::ensure!(
            !doc.dirty() && !doc.saving() && !doc.conflict(),
            "Save the scene before selecting evidence."
        );
        let scene = files
            .selected_scene()
            .context("Choose a scene from Explorer.")?;
        let mut span = files
            .atlas_selection()
            .context("Select a passage in the scene.")?;
        span.sort();
        let excerpt = files.selected_excerpt().context("Select evidence first.")?;
        anyhow::ensure!(
            !excerpt.trim().is_empty() && excerpt.len() <= 4096,
            "Select up to 4 KiB of saved prose."
        );
        self.draft = Some(Draft {
            change: Change {
                property: String::new(),
                value: excerpt.trim().into(),
                audience: Audience::Author,
                day: scene.day,
                reveal: scene.id.clone(),
                scene: scene.id,
                span,
                revision: digest(doc.text()),
            },
            excerpt: excerpt.into(),
            evidence: None,
        });
        self.notice.clear();
        Ok(())
    }

    pub(super) fn poll(&mut self) -> bool {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(Output::History(review, impact))) => {
                    if let Some(history) = &mut self.history {
                        history.show(impact, &review);
                    }
                    self.review = Some(review);
                }
                Ok(Ok(Output::Versions(versions))) => {
                    if versions.is_empty() {
                        self.notice = "Create a snapshot in Manuscript → Versions first.".into();
                    } else {
                        self.versions = Some(versions);
                    }
                }
                Ok(Ok(Output::Compared(compared, binding))) => {
                    self.versions = None;
                    if compared.passages().is_empty() {
                        self.notice = "No passage changes in this scene.".into();
                    } else {
                        self.queue = Some(Queue {
                            compared,
                            binding: binding.map(|b| *b),
                            current: 0,
                            staged: Default::default(),
                        });
                    }
                }
                Ok(Ok(Output::Reviewed(review))) => {
                    self.queue = None;
                    self.versions = None;
                    self.review = Some(review);
                    self.draft = None;
                }
                Ok(Err(e)) => self.notice = format!("{e:#}"),
                Err(async_channel::TryRecvError::Closed) => {
                    self.notice = "Memory worker stopped.".into()
                }
                Err(async_channel::TryRecvError::Empty) => return false,
            }
            self.pending = None;
            return !self.comparing;
        }
        false
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, files: &Files) -> Option<Source> {
        let book = files.novel.as_ref()?;
        if self.jump.is_some() {
            ui.spinner();
            return None;
        }
        if self.pending.is_some() {
            ui.spinner();
            if self.comparing && ui.button("Cancel comparison").clicked() {
                self.pending = None;
                self.versions = None;
            }
            return None;
        }
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
        let Some(review) = self.review.clone() else {
            ui.weak("Review changes from saved linear scenes. Only approved, disclosed state can enter a request.");
            if ui.button("Load state changes").clicked() {
                self.run(files, Job::Load);
            }
            return None;
        };
        if self.history.is_some() {
            self.history_ui(ui, files, book, &review);
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Revision {}", review.revision()));
            if review.revision() > 0
                && self.queue.is_none()
                && self.draft.is_none()
                && self.versions.is_none()
                && ui.small_button("History").clicked()
            {
                self.history = Some(history::History::new(review.revision()));
            }
            if self.queue.is_none() && self.draft.is_none() && ui.small_button("Reload").clicked() {
                self.run(files, Job::Load);
            }
        });
        if let Some(scene) = files.selected_scene()
            && let Some(i) = book.scenes.iter().position(|s| s.id == scene.id)
        {
            if self.draft.is_none()
                && self.queue.is_none()
                && self.versions.is_none()
                && self.pending.is_none()
            {
                self.questions(ui, files, &review, &scene);
                if self.jump.is_some() {
                    return None;
                }
            }
            ui.collapsing(
                format!("State at {} · day {}", scene.title, scene.day),
                |ui| {
                    ui.weak("Author inspection of the loaded revision. Reload after edits.");
                    let current = review.inspect(i + 1, scene.day);
                    if current.is_empty() {
                        ui.weak("No current changes.");
                    }
                    for item in current {
                        let c = &item.proposal.change;
                        ui.label(format!(
                            "{} · {} = {}",
                            audience_label(&c.audience),
                            c.property,
                            c.value
                        ));
                    }
                },
            );
        }
        if let Some(draft) = &mut self.draft {
            let c = &mut draft.change;
            ui.weak(format!(
                "Evidence · {} · {}–{}",
                c.scene, c.span[0], c.span[1]
            ));
            ui.label(&draft.excerpt);
            ui.add(
                egui::TextEdit::singleline(&mut c.property).hint_text("Property, e.g. Key holder"),
            );
            ui.label("Proposed value");
            ui.add(egui::TextEdit::multiline(&mut c.value).desired_rows(2));
            ui.horizontal_wrapped(|ui| {
                ui.label("Story day");
                ui.add(egui::DragValue::new(&mut c.day));
            });
            ui.label("Who knows this?");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut c.audience, Audience::Author, "Author only");
                ui.selectable_value(&mut c.audience, Audience::World, "World");
                ui.selectable_value(&mut c.audience, Audience::Reader, "Reader");
                if ui
                    .selectable_label(matches!(c.audience, Audience::Character(_)), "Character")
                    .clicked()
                {
                    c.audience = Audience::Character(String::new());
                }
                if ui
                    .selectable_label(matches!(c.audience, Audience::Narrator(_)), "Narrator")
                    .clicked()
                {
                    c.audience = Audience::Narrator(String::new());
                }
            });
            if let Audience::Character(id) = &mut c.audience
                && !review.characters().is_empty()
            {
                ui.push_id("draft", |ui| character_picker(ui, &review, id));
            } else if let Audience::Character(id) | Audience::Narrator(id) = &mut c.audience {
                ui.add(egui::TextEdit::singleline(id).hint_text("Viewpoint ID"));
            }
            if review.references().next().is_some() {
                ui.label("Supporting story-bible evidence");
                egui::ComboBox::from_id_salt("ledger-reference")
                    .selected_text(
                        draft
                            .evidence
                            .as_ref()
                            .map_or_else(|| "Scene only".into(), story_ledger::Reference::label),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut draft.evidence, None, "Scene only");
                        for reference in review.references() {
                            ui.selectable_value(
                                &mut draft.evidence,
                                Some(reference.clone()),
                                reference.label(),
                            );
                        }
                    });
            }
            ui.label("Reveal from");
            egui::ComboBox::from_id_salt("ledger-reveal")
                .selected_text(
                    book.scenes
                        .iter()
                        .find(|s| s.id == c.reveal)
                        .map_or(&c.reveal, |s| &s.title),
                )
                .show_ui(ui, |ui| {
                    for scene in book.scenes.iter().skip_while(|s| s.id != c.scene) {
                        ui.selectable_value(&mut c.reveal, scene.id.clone(), &scene.title);
                    }
                });
            let label = if self.queue.is_some() {
                "Keep in queue"
            } else {
                "Stage for review"
            };
            if ui.button(label).clicked() {
                let mut next = draft.clone();
                next.change.property = next.change.property.trim().into();
                next.change.value = next.change.value.trim().into();
                if next.change.property.is_empty() || next.change.value.is_empty() {
                    self.notice = "Enter a property and proposed value.".into();
                } else if let Some(queue) = &mut self.queue {
                    queue.staged.insert(queue.current, next);
                    self.draft = None;
                    self.notice.clear();
                } else {
                    self.run(files, Job::Stage(Box::new(next)));
                }
            } else if ui.small_button("Discard draft").clicked() {
                self.draft = None;
            }
            return None;
        }
        if self.queue.is_some() {
            return self.passages(ui, files);
        }
        if let Some(versions) = &self.versions {
            ui.label("Choose a saved version");
            let mut chosen = None;
            for version in versions {
                if ui
                    .button(format!("{} · {}", version.label, version_time(version)))
                    .clicked()
                {
                    chosen = Some(version.clone());
                }
            }
            if ui.small_button("Cancel").clicked() {
                self.versions = None;
            } else if let Some(version) = chosen
                && let Some(scene) = files.selected_scene()
            {
                self.run(files, Job::Compare(version, scene.id));
            }
            return None;
        }
        if files.tool(ActionKind::Versions).is_some()
            && files.selected_scene().is_some()
            && ui.button("Compare saved passages").clicked()
        {
            self.run(files, Job::Versions);
            return None;
        }
        if ui.button("Extract from selection").clicked()
            && let Err(e) = self.select(files)
        {
            self.notice = e.to_string();
        }
        for item in review.items().iter().rev() {
            let c = &item.proposal.change;
            ui.separator();
            ui.strong(format!("#{} · {} · {:?}", item.id, c.property, item.status));
            ui.weak(format!(
                "{} · Day {} · Reveal {}",
                audience_label(&c.audience),
                c.day,
                book.scenes
                    .iter()
                    .find(|s| s.id == c.reveal)
                    .map_or(&c.reveal, |s| &s.title)
            ));
            if let Some(version) = item.proposal.compared_version() {
                ui.weak(format!(
                    "Compared with {} · {}",
                    version.label,
                    version_time(version)
                ));
            }
            if let Some(prior) = item
                .proposal
                .previous
                .and_then(|id| review.items().iter().find(|r| r.id == id))
            {
                ui.label(format!("Previous · {}", prior.proposal.change.value));
            }
            for reference in item.proposal.references() {
                ui.weak(format!("Story bible · {}", reference.label()));
            }
            ui.label(&c.value);
            if item.stale {
                let message = history::reasons(item, &review, book);
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            if !item.stale
                && let Some(scene) = book.scenes.iter().find(|s| s.id == c.scene)
                && ui
                    .link(format!("{} · {}–{}", scene.title, c.span[0], c.span[1]))
                    .clicked()
            {
                return Some(Source {
                    path: scene.path(),
                    revision: c.revision.clone(),
                    span: Some(c.span),
                });
            }
            ui.weak(format!(
                "Author · revision {} · {}",
                item.decision,
                item.changed
                    .get(..16)
                    .unwrap_or(&item.changed)
                    .replace('T', " ")
                    + " UTC"
            ));
            ui.push_id(item.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if item.status == Status::Pending {
                        if ui
                            .add_enabled(!item.stale, egui::Button::new("Approve"))
                            .clicked()
                        {
                            self.run(files, Job::Decide(item.id, Status::Approved));
                        }
                        if ui.button("Dismiss").clicked() {
                            self.run(files, Job::Decide(item.id, Status::Dismissed));
                        }
                    } else if ui.small_button("Undo decision").clicked() {
                        self.run(files, Job::Decide(item.id, Status::Pending));
                    }
                });
            });
        }
        None
    }
}

fn version_time(version: &Snapshot) -> String {
    version
        .created_at
        .get(..19)
        .unwrap_or(&version.created_at)
        .replace('T', " ")
}

fn audience_label(audience: &Audience) -> String {
    match audience {
        Audience::Character(name) => format!("Character · {name}"),
        Audience::Narrator(name) => format!("Narrator · {name}"),
        Audience::Author => "Author only".into(),
        Audience::World => "World".into(),
        Audience::Reader => "Reader".into(),
    }
}

impl LedgerPanel {
    fn passages(&mut self, ui: &mut egui::Ui, files: &Files) -> Option<Source> {
        let queue = self.queue.as_mut()?;
        let compared = &queue.compared;
        let scene = compared.scene();
        let count = compared.passages().len();
        ui.strong(format!("{} · {}", scene.title, compared.version().label));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(queue.current > 0, egui::Button::new("Previous"))
                .clicked()
            {
                queue.current -= 1;
            }
            ui.label(format!("{} / {count}", queue.current + 1));
            if ui
                .add_enabled(queue.current + 1 < count, egui::Button::new("Next"))
                .clicked()
            {
                queue.current += 1;
            }
        });
        let passage = &compared.passages()[queue.current];
        if !passage.before.is_empty() {
            ui.weak("In version");
            ui.label(&passage.before);
        }
        if passage.after.trim().is_empty() {
            ui.weak("Removed · no current evidence");
        } else {
            if ui
                .link(format!(
                    "Saved scene · {}–{}",
                    passage.span[0], passage.span[1]
                ))
                .clicked()
            {
                return Some(Source {
                    path: scene.path(),
                    span: Some(passage.span),
                    revision: compared.revision().to_owned(),
                });
            }
            ui.label(&passage.after);
            let existing = queue.staged.get(&queue.current);
            let label = if existing.is_some() {
                "Edit proposal"
            } else {
                "Propose change"
            };
            if ui.button(label).clicked() {
                match compared.draft(queue.current) {
                    Ok(change) => {
                        self.draft = Some(existing.cloned().unwrap_or_else(|| Draft {
                            change,
                            excerpt: passage.after.clone(),
                            evidence: None,
                        }))
                    }
                    Err(e) => self.notice = e.to_string(),
                }
            }
            if existing.is_some() && ui.small_button("Remove from queue").clicked() {
                queue.staged.remove(&queue.current);
            }
        }
        ui.separator();
        let mut go = None;
        for (i, draft) in &queue.staged {
            let c = &draft.change;
            if ui
                .link(format!(
                    "{} · {} · {} = {}",
                    i + 1,
                    audience_label(&c.audience),
                    c.property,
                    c.value
                ))
                .clicked()
            {
                go = Some(*i);
            }
        }
        if let Some(i) = go {
            queue.current = i;
        }
        if !queue.staged.is_empty()
            && ui
                .button(format!("Stage for review ({})", queue.staged.len()))
                .clicked()
        {
            let changes = queue
                .staged
                .values()
                .map(|draft| (draft.change.clone(), draft.evidence.clone()))
                .collect();
            let job = Job::StageEdits(compared.clone(), changes);
            self.run(files, job);
        } else if ui.small_button("Cancel comparison").clicked() {
            self.queue = None;
            self.notice.clear();
        }
        None
    }
}
