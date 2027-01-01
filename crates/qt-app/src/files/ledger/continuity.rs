//! Author-only questions over approved changes. Keep both cited selections
//! local to their active scene. A jump cannot replace an unsaved buffer.
use super::*;
use qt_runtime::qt_extensions::workbench::UiLease;
use std::sync::Weak;

pub(super) struct Jump {
    book: Weak<qt_novel::Book>,
    document: Weak<()>,
    path: PathBuf,
    span: [usize; 2],
    ready: Receiver<Result<Weak<UiLease>>>,
}

impl LedgerPanel {
    pub(super) fn questions(
        &mut self,
        ui: &mut egui::Ui,
        files: &Files,
        review: &Review,
        scene: &qt_novel::Scene,
    ) {
        let path = scene.path();
        for (first, second) in review.possible_conflicts() {
            let c = &first.proposal.change;
            if c.scene != scene.id {
                continue;
            }
            ui.separator();
            ui.strong("Possible inconsistency");
            ui.label(format!(
                "{} · {} · Day {}",
                c.property,
                audience_label(&c.audience),
                c.day
            ));
            ui.weak("Was this change intentional within the scene?");
            for item in [first, second] {
                ui.label(&item.proposal.change.value);
                if !ui
                    .push_id((first.id, second.id, item.id), |ui| {
                        ui.button(format!("Show #{}", item.id)).clicked()
                    })
                    .inner
                {
                    continue;
                }
                let Some(doc) = files.active().filter(|doc| {
                    doc.path() == path && !doc.conflict() && !doc.saving() && !doc.dirty()
                }) else {
                    self.notice = "Save or resolve the scene before comparing evidence.".into();
                    return;
                };
                let Some(book) = files.novel.clone() else {
                    return;
                };
                let check = crate::manuscript::authorize(
                    &files.engine,
                    &files.binding,
                    ActionKind::StoryContext,
                );
                let root = files.engine.cwd().to_owned();
                let (tx, rx) = async_channel::bounded(1);
                let revision = review.revision();
                let pair = [
                    (first.id, first.proposal.clone()),
                    (second.id, second.proposal.clone()),
                ];
                let text = doc.text().to_owned();
                let expected = c.revision.clone();
                self.jump = Some(Jump {
                    book: Arc::downgrade(&book),
                    document: doc.revision_marker(),
                    path,
                    span: item.proposal.change.span,
                    ready: rx,
                });
                self.notice.clear();
                let ctx = ui.ctx().clone();
                files.engine.spawn(async move {
                    let result = tokio::task::spawn_blocking(move || -> Result<_> {
                        let lease = check().map_err(anyhow::Error::msg)?;
                        let fresh = story_ledger::open(&root, &book)?;
                        anyhow::ensure!(
                            digest(&text) == expected
                                && fresh.revision() == revision
                                && fresh.possible_conflicts().iter().any(|&(a, b)| {
                                    a.id == pair[0].0
                                        && b.id == pair[1].0
                                        && a.proposal == pair[0].1
                                        && b.proposal == pair[1].1
                                }),
                            "Evidence changed. Reload state changes."
                        );
                        Ok(Arc::new(lease))
                    })
                    .await
                    .unwrap_or_else(|err| Err(err.into()));
                    let grant = result.as_ref().ok().cloned();
                    if tx
                        .try_send(result.map(|lease| Arc::downgrade(&lease)))
                        .is_ok()
                    {
                        ctx.request_repaint();
                        if grant.is_some() {
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(1),
                                tx.closed(),
                            )
                            .await;
                        }
                    }
                    drop(grant);
                });
                return;
            }
        }
    }

    pub(in crate::files) fn poll_jump(&mut self, files: &mut Files) {
        let Some(jump) = self.jump.take() else { return };
        match jump.ready.try_recv() {
            Err(async_channel::TryRecvError::Empty) => self.jump = Some(jump),
            Ok(Ok(lease)) => {
                if let Some(_grant) = lease.upgrade()
                    && jump.book.upgrade().is_some_and(|book| {
                        files
                            .novel
                            .as_ref()
                            .is_some_and(|active| Arc::ptr_eq(active, &book))
                    })
                    && files.active().is_some_and(|doc| {
                        doc.path() == jump.path
                            && !doc.conflict()
                            && !doc.saving()
                            && !doc.dirty()
                            && jump.document.ptr_eq(&doc.revision_marker())
                    })
                    && files.reveal_open_range(&jump.path, jump.span)
                {
                    return;
                }
                self.notice = "Scene or access changed. Reload state changes.".into();
            }
            Ok(Err(e)) => self.notice = format!("{e:#}"),
            Err(_) => self.notice = "Source check interrupted.".into(),
        }
    }
}
