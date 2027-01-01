use super::*;
use qt_core::activity::{ActivityCursor, ActivitySnapshot};

type Snapshot = (ActivitySnapshot, ActivitySnapshot);

pub(super) struct Feed {
    dismiss: mpsc::SyncSender<Vec<(bool, RecoveredRun)>>,
    snapshots: crate::wake::Inbox<Result<Snapshot, String>>,
}

impl Feed {
    pub fn start(home: &qt_core::AgentHome) -> Self {
        let stores = [ActivityStore::new(home), ActivityStore::decisions(home)];
        let (dismiss, commands) = mpsc::sync_channel::<Vec<(bool, RecoveredRun)>>(16);
        let (tx, snapshots) = async_channel::bounded(1);
        thread::spawn(move || {
            let mut cursors: Option<(ActivityCursor, ActivityCursor)> = None;
            let mut pending: Vec<(bool, RecoveredRun)> = Vec::new();
            loop {
                let mut read = || -> anyhow::Result<Snapshot> {
                    for (decision, r) in pending.drain(..) {
                        stores[usize::from(decision)].dismiss(&r.project, &r.session, &r.id)?;
                    }
                    let mut runs = stores[0].snapshot(cursors.as_ref().map(|p| &p.0))?;
                    let mut decisions = stores[1].snapshot(cursors.as_ref().map(|p| &p.1))?;
                    // Closed decisions lose their private owner record. Recover a
                    // navigation target only from an exact same-project run.
                    for review in decisions.timeline.drain(..) {
                        let mut review = review;
                        if let Some(run) = runs.timeline.iter().find(|r| {
                            r.parent.is_none()
                                && r.project_id == review.project_id
                                && Some(&r.id) == review.parent.as_ref()
                        }) {
                            review.session.clone_from(&run.session);
                        }
                        runs.timeline.push(review);
                    }
                    runs.timeline.sort_by(|a, b| {
                        b.started_ms
                            .or(b.ended_ms)
                            .cmp(&a.started_ms.or(a.ended_ms))
                            .then_with(|| a.id.cmp(&b.id))
                    });
                    cursors = Some((runs.cursor.clone(), decisions.cursor.clone()));
                    Ok((runs, decisions))
                };
                if tx
                    .send_blocking(read().map_err(|e| format!("Activity sync failed · {e:#}")))
                    .is_err()
                {
                    break;
                }
                match commands.recv_timeout(Duration::from_secs(1)) {
                    Ok(batch) => pending = batch,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        Self {
            dismiss,
            snapshots: snapshots.into(),
        }
    }
}

impl Activity {
    pub(in crate::desktop) fn poll(
        &mut self,
        work: &mut [Workspace],
        wake: &std::task::Waker,
    ) -> Option<String> {
        if self.error.is_some() {
            return self.error.take();
        }
        let feed = self.feed.as_mut()?;
        let (runs, decisions) = match feed.snapshots.poll(wake) {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                self.timeline.clear();
                return Some(e);
            }
            Err(_) => return None,
        };
        for w in work.iter_mut() {
            for t in &mut w.threads {
                if t.chat
                    .run_id()
                    .is_some_and(|id| runs.dismissed.iter().any(|s| s == id))
                {
                    t.dismissed = true;
                }
            }
        }
        self.timeline = runs.timeline;
        self.recovered = runs.attention;
        self.live = runs.live;
        self.decisions = decisions
            .attention
            .into_iter()
            .filter_map(|r| Some((decision_session(&r.session)?, r)))
            .collect();
        self.live_decisions = decisions
            .live
            .into_iter()
            .filter_map(|r| {
                // The feed can lag approval by one snapshot. A local review
                // stays local even after the queue and lease are both gone.
                let owner: qt_core::decisions::DecisionOwner =
                    serde_json::from_str(&r.session).ok()?;
                if work
                    .iter()
                    .any(|w| w.runtime.engine().issued_decision(&owner))
                {
                    return None;
                }
                Some((owner.session, r))
            })
            .collect();
        None
    }

    pub(super) fn dismiss(&mut self, key: &Target, local: Option<(&str, RunOutcome)>) {
        let Some(feed) = &self.feed else { return };
        let mut batch: Vec<_> = self
            .decisions
            .iter()
            .filter(|(session, r)| r.project == key.0 && session == &key.1)
            .map(|(_, r)| (true, r.clone()))
            .chain(
                self.recovered
                    .iter()
                    .filter(|r| r.project == key.0 && r.session == key.1)
                    .map(|r| (false, r.clone())),
            )
            .collect();
        if let Some((id, outcome)) = local
            && !batch.iter().any(|(_, r)| r.id == id)
        {
            batch.push((
                false,
                RecoveredRun {
                    project: key.0.clone(),
                    session: key.1.clone(),
                    id: id.into(),
                    outcome,
                },
            ));
        }
        if !batch.is_empty() && feed.dismiss.try_send(batch).is_err() {
            self.error = Some("Activity busy. Try dismissing again.".into());
        }
    }
}
fn decision_session(session: &str) -> Option<String> {
    serde_json::from_str::<qt_core::decisions::DecisionOwner>(session)
        .ok()
        .map(|owner| owner.session)
}
