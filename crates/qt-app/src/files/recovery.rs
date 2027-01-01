//! Per-project editor checkpoints share the desktop's ordered file worker.
//! Only immutable snapshots leave the UI. Never persist egui ids or undo state.
use super::*;
use qt_core::documents::{RecoveryStore, RecoveryTab};

type Selection = [usize; 2];
type Stamp = Vec<(PathBuf, Revision, Revision, Option<Selection>)>;
pub(super) type Restored = Result<(RecoveryStore, Documents, Vec<RecoveryTab>), String>;

pub(crate) struct Checkpoint {
    store: Arc<RecoveryStore>,
    tabs: Vec<RecoveryTab>,
    result: Sender<Result<(), String>>,
    saves: Vec<PendingWrite>,
}
impl Checkpoint {
    pub(crate) fn write(self) {
        let result = self.store.save(&self.tabs).map_err(|e| format!("{e:#}"));
        let _ = self.result.try_send(result);
        // The recovery file now describes the text being saved (or newer
        // unsaved text). Older checkpoints cannot land after this write.
        for write in self.saves {
            write.run();
        }
    }
}

pub(super) struct PendingWrite {
    pub access: EditorFiles,
    pub request: Arc<Save>,
    pub reservation: tokio::sync::OwnedRwLockReadGuard<()>,
    pub tx: Sender<Event>,
}
impl PendingWrite {
    pub fn run(self) {
        let _reservation = self.reservation;
        let result = self
            .request
            .write(&self.access)
            .map(|()| self.request.content_revision())
            .map_err(|e| e.to_string());
        let _ = self.tx.try_send(Event::Saved(self.request, result));
    }
}
#[derive(Default)]
pub(super) struct Recovery {
    pub enabled: bool,
    pub comparison: Option<(Revision, EditorFile)>,
    pub retained: usize,
    restored_tab: Option<PathBuf>,
    pub store: Option<Arc<RecoveryStore>>,
    pub saves: Vec<PendingWrite>,
    pub cursors: BTreeMap<PathBuf, Selection>,
    pub restore: BTreeSet<PathBuf>,
    stamp: Stamp,
    pending: Option<Receiver<Result<(), String>>>,
    last: Option<Instant>,
    pub error: Option<String>,
}

impl Recovery {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }
}
impl Files {
    pub(super) fn restore_tabs(&mut self, recovered: Restored) {
        let (store, docs, tabs) = match recovered {
            Ok(state) => state,
            Err(message) => {
                self.recovery.error = Some(format!("Draft recovery unavailable · {message}"));
                return;
            }
        };
        let unavailable = store.retained_count();
        self.recovery.retained = unavailable;
        if unavailable > 0 {
            self.notice = format!("{unavailable} unavailable drafts kept for recovery");
        } else if let Some(path) = store.unavailable_last() {
            self.lookup_error = Some((
                path.to_owned(),
                format!("Could not reopen {}.", path.display()),
            ));
        } else if docs.iter().any(Document::dirty) {
            self.notice = "Recovered unsaved edits".into();
        }
        self.atlas_paths.take();
        self.documents = docs;
        self.recovery.store = Some(Arc::new(store));
        // Version one used activation order alone. Stable sorting also keeps
        // retained drafts with coinciding positions in deterministic order.
        let mut strip: Vec<_> = tabs.iter().collect();
        strip.sort_by_key(|tab| tab.position.unwrap_or(usize::MAX));
        self.tab_order = strip.into_iter().map(|tab| tab.path.clone()).collect();
        self.parked.clear();
        for tab in tabs {
            if let Some(selection) = tab.selection {
                self.recovery.cursors.insert(tab.path.clone(), selection);
                self.recovery.restore.insert(tab.path.clone());
            }
            self.parked.push(tab.path);
        }
        self.selected = self.parked.pop();
        self.recovery.restored_tab.clone_from(&self.selected);
        // Rewrite once to drop stale clean paths and reconcile saves that
        // reached disk before the previous process could acknowledge them.
        self.recovery.stamp.clear();
    }

    /// Recovery is asynchronous and can arrive several frames after layout restore.
    pub(crate) fn take_restored_tab(&mut self) -> Option<PathBuf> {
        self.recovery.restored_tab.take()
    }

    fn tab_stamp(&self) -> Stamp {
        self.parked
            .iter()
            .chain(self.selected.iter())
            .filter_map(|path| {
                let doc = self.documents.get(path)?;
                Some((
                    path.clone(),
                    doc.revision(),
                    doc.disk_revision(),
                    self.recovery.cursors.get(path).copied(),
                ))
            })
            .collect()
    }

    /// Only one in-flight snapshot during editing. Shutdown writes follow
    /// pending work on the same FIFO so a late write cannot resurrect a draft.
    pub(crate) fn checkpoint(&mut self, force: bool, discard: bool) -> Option<Checkpoint> {
        let store = self.recovery.store.as_ref()?.clone();
        let force = force || !self.recovery.saves.is_empty();
        if let Some(pending) = &self.recovery.pending {
            match pending.try_recv() {
                Ok(Ok(())) => self.recovery.error = None,
                Err(async_channel::TryRecvError::Empty) if !force => return None,
                Err(async_channel::TryRecvError::Empty) => (),
                error => {
                    let detail = match error {
                        Ok(Err(e)) => e,
                        _ => "worker stopped".to_owned(),
                    };
                    self.recovery.error = Some(format!("Draft recovery failed · {detail}"));
                    self.recovery.stamp.clear();
                    self.recovery.last = None;
                }
            }
            self.recovery.pending = None;
        }
        if !force
            && self
                .recovery
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_millis(350))
        {
            return None;
        }
        self.recovery.last = Some(Instant::now());
        let stamp = self.tab_stamp();
        if self.recovery.saves.is_empty()
            && !discard
            && stamp == self.recovery.stamp
            && self.recovery.error.is_none()
        {
            return None;
        }
        let tabs = if discard {
            vec![]
        } else {
            stamp
                .iter()
                .filter_map(|(path, _, _, selection)| {
                    let doc = self.documents.get(path)?;
                    let mut tab = RecoveryTab::capture(doc, *selection);
                    tab.position = self.tab_order.iter().position(|item| item == path);
                    Some(tab)
                })
                .collect()
        };
        let (result, rx) = async_channel::bounded(1);
        self.recovery.pending = Some(rx);
        self.recovery.stamp = stamp;
        Some(Checkpoint {
            store,
            tabs,
            result,
            saves: std::mem::take(&mut self.recovery.saves),
        })
    }
}

impl Files {
    pub fn retained_drafts(&self) -> usize {
        self.recovery.retained
    }

    pub(super) fn compare_changes(&self) {
        let (Some(access), Some(doc)) = (self.access.clone(), self.active()) else {
            return;
        };
        let revision = doc.revision();
        let path = doc.path().to_owned();
        let tx = self.tx.clone();
        self.engine.spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || access.load(path).map_err(|e| e.to_string()))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx.send(Event::Compare(revision, result)).await;
        });
    }

    pub(crate) fn comparison_pending(&self) -> bool {
        self.recovery.comparison.is_some()
    }

    pub fn comparison(&mut self, ctx: &egui::Context) {
        let Some((revision, file)) = self.recovery.comparison.as_ref() else {
            return;
        };
        let Some(doc) = self
            .documents
            .get(&file.path)
            .filter(|d| d.conflict() && d.revision() == *revision)
        else {
            self.recovery.comparison = None;
            self.notice = "Document changed. Compare again.".into();
            return;
        };
        let mut choice = None;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new(("disk comparison",doc.id()))).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()*0.8).clamp(300.,960.));
            ui.heading("Compare changes");
            ui.weak(file.path.display().to_string());
            ui.columns(2,|cols|{
                for (column,(heading,contents)) in cols.iter_mut().zip([("Your draft",doc.text()),("On disk",file.contents.as_str())]){
                    column.strong(heading);
                    egui::ScrollArea::both().id_salt(heading).max_height(ctx.content_rect().height()*0.50).show(column,|ui|{
                        ui.add(egui::Label::new(egui::RichText::new(contents).monospace()).selectable(true).extend());
                    });
                }
            });
            ui.separator();
            ui.label("Keep your draft to continue editing. Saving later will replace the disk version shown here.");
            ui.horizontal_wrapped(|ui|{
                cancel=ui.button("Cancel").clicked()||ui.input(|i|i.key_pressed(egui::Key::Escape));
                if ui.button("Discard draft and use disk").clicked(){choice=Some(false);}
                if ui.button("Keep draft").clicked(){choice=Some(true);}
            });
        });
        if let Some(keep) = choice
            && let Some((revision, file)) = self.recovery.comparison.take()
        {
            let path = file.path.clone();
            if let Some(doc) = self.documents.get_mut(&path)
                && doc.resolve_conflict(revision, file, keep).is_ok()
            {
                self.recovery.restore.insert(path);
                self.notice = if keep {
                    "Kept draft · Save when ready"
                } else {
                    "Using disk version"
                }
                .into();
            }
        } else if cancel {
            self.recovery.comparison = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_before_save_cannot_resurrect_superseded_text_after_exit() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let path = Path::new("draft.md");
        std::fs::write(project.join(path), "disk").unwrap();
        let home = qt_core::AgentHome::new(dir.path().join("home"));
        let engine = qt_core::Engine::builder(home.clone(), &project)
            .startup_migrations(false)
            .build()
            .unwrap();
        let mut files = Files::new(engine, true);
        let deadline = Instant::now() + Duration::from_secs(5);
        while files.access.is_none() {
            files.poll(std::task::Waker::noop());
            assert!(Instant::now() < deadline, "{}", files.notice);
            std::thread::sleep(Duration::from_millis(5));
        }
        files.show_document(path.into(), "disk".into());
        let edit = |f: &mut Files, text: &str| {
            let d = f.documents.get_mut(path).unwrap();
            d.edit(d.revision(), |value| *value = text.to_string())
                .unwrap();
        };
        edit(&mut files, "first");
        let earlier = files.checkpoint(true, false).unwrap();
        edit(&mut files, "second");
        files.save();
        let save = files.checkpoint(false, false).unwrap();
        earlier.write();
        assert_eq!(std::fs::read_to_string(project.join(path)).unwrap(), "disk");
        save.write();
        // Simulate exit without receiving the event or writing a clean snapshot.
        drop(files);
        let access = EditorFiles::open(&project).unwrap();
        let (_store, docs, _) = RecoveryStore::open(&home, &access).unwrap();
        let restored = docs.get(path).unwrap();
        assert_eq!(restored.text(), "second");
        assert!(!restored.dirty() && !restored.conflict());
    }
}
