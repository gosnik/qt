//! Single-writer mailbox. Only the newest immutable snapshot can wait behind
//! the current write. Each operation acquires a fresh Novelist UI lease.
use super::*;
use qt_novel::TwineRecovery;
use std::thread;
type Work = Box<dyn FnOnce(&TwineRecovery) + Send>;

pub(super) struct Session {
    queue: async_channel::Sender<Work>,
    worker: Option<thread::JoinHandle<()>>,
    status: Option<async_channel::Receiver<Result<()>>>,
    error: Option<String>,
    pub(super) offer: Option<(Draft, bool, Option<[usize; 2]>)>,
}

impl Session {
    fn open(home: &qt_core::AgentHome, root: &Path) -> Result<Self> {
        let project = qt_core::projects::ProjectStore::new(home).identity(root)?;
        let store = TwineRecovery::open(&home.root().join("recovery"), root, &project)?;
        let offer = store.load_with_selection()?.map(|(draft, selection)| {
            let current = draft.current_on_disk().unwrap_or(false);
            (draft, current, selection)
        });
        let (queue, rx) = async_channel::bounded::<Work>(1);
        let worker = thread::Builder::new()
            .name("twine-recovery".into())
            .spawn(move || {
                while let Ok(work) = rx.recv_blocking() {
                    work(&store);
                }
            })?;
        Ok(Self {
            queue,
            worker: Some(worker),
            status: None,
            error: None,
            offer,
        })
    }

    pub(super) fn finish(&mut self) {
        self.queue.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    fn save(
        &mut self,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        draft: Draft,
        selection: Option<[usize; 2]>,
        ctx: egui::Context,
    ) {
        let check = authorize(engine, binding, ActionKind::Publishing);
        let (tx, rx) = async_channel::bounded(1);
        self.status = Some(rx);
        self.error = None;
        let _ = self.queue.force_send(Box::new(move |store| {
            let result = check()
                .map_err(anyhow::Error::msg)
                .and_then(|_lease| store.save_with_selection(&draft, selection));
            let _ = tx.try_send(result);
            ctx.request_repaint();
        }));
    }

    pub(super) fn status(&mut self, ui: &mut egui::Ui) -> bool {
        if let Some(rx) = &self.status {
            match rx.try_recv() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => self.error = Some(format!("Recovery copy failed · {e:#}")),
                Err(async_channel::TryRecvError::Empty) => {
                    ui.weak("Saving recovery copy…");
                    return false;
                }
                Err(_) => self.error = Some("Recovery worker stopped".into()),
            }
            self.status = None;
        }
        if let Some(message) = &self.error {
            ui.label(message);
            return ui.button("Retry recovery save").clicked();
        }
        ui.weak("Recovery copy saved locally");
        false
    }
}

impl Panel {
    pub(super) fn selection(&self) -> Option<[usize; 2]> {
        let draft = self.draft.as_ref()?;
        let passage = draft.source.passages().get(draft.selected)?;
        let range = self.carets.get(&passage.id)?;
        Some([range.secondary.index.into(), range.primary.index.into()])
    }

    pub(super) fn save_snapshot(
        &mut self,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        ctx: &egui::Context,
    ) {
        let selection = self.selection();
        if let (Some(session), Some(draft)) = (&mut self.session, &self.draft) {
            session.save(engine, binding, draft.clone(), selection, ctx.clone());
        }
    }

    pub(super) fn clear_snapshot(&mut self, engine: &qt_core::Engine, binding: &Option<UiBinding>) {
        let Some(session) = &mut self.session else {
            *self = Self::default();
            return;
        };
        let check = authorize(engine, binding, ActionKind::Publishing);
        let (tx, rx) = async_channel::bounded(1);
        self.pending = Some(rx);
        // Do not replace the last checkpoint with a discard that might fail
        // authorization. Serialize the acknowledgement after that checkpoint.
        let queue = session.queue.clone();
        engine.spawn(async move {
            let _ = queue
                .send(Box::new(move |store| {
                    let result = check().map_err(anyhow::Error::msg).and_then(|_lease| {
                        store.clear()?;
                        Ok(Reply::Closed)
                    });
                    let _ = tx.try_send(result);
                }))
                .await;
        });
    }

    pub(super) fn recovery_prompt(
        &mut self,
        ui: &mut egui::Ui,
        engine: &qt_core::Engine,
        binding: &Option<UiBinding>,
        files: &Files,
    ) -> bool {
        if self.no_recovery {
            return false;
        }
        let Some(session) = &self.session else {
            if self.message.is_empty() || ui.button("Retry story recovery").clicked() {
                let home = engine.home().clone();
                self.job(engine, binding, files, move |root| {
                    Ok(Reply::Session(Box::new(Session::open(&home, root)?)))
                });
                ui.spinner();
            } else if ui
                .button("Continue without recovery")
                .on_hover_text(
                    "Leave the existing copy untouched. Export your work before closing.",
                )
                .clicked()
            {
                self.no_recovery = true;
                self.message.clear();
            }
            return true;
        };
        let Some((draft, current, _)) = &session.offer else {
            return false;
        };
        ui.strong("Resume story draft");
        ui.label(draft.source.title());
        ui.weak(
            draft
                .path
                .strip_prefix(engine.cwd())
                .unwrap_or(&draft.path)
                .display()
                .to_string(),
        );
        ui.label(format!(
            "{} · {} text · {} map edits",
            draft.source.passages()[draft.selected].name,
            draft.edits.len(),
            draft.source.structural_edits()
        ));
        if let Some(ifid) = draft.source.metadata()["ifid"].as_str() {
            ui.small(ifid);
        }
        if !draft.source.parts().is_empty() {
            super::parts::list(ui, engine.cwd(), &draft.source);
        }
        if !current {
            ui.label("Source changed or unavailable. Recover your draft, then review Reimport changes before exporting.");
        }
        if ui.button("Recover draft").clicked() {
            let draft = draft.clone();
            self.job(engine, binding, files, move |_| Ok(Reply::Loaded(draft)));
        } else if self.discard {
            if ui.button("Confirm discard").clicked() {
                self.clear_snapshot(engine, binding);
            } else if ui.button("Keep draft").clicked() {
                self.discard = false;
            }
        } else if ui.button("Discard recovery copy").clicked() {
            self.discard = true;
        }
        true
    }
}
