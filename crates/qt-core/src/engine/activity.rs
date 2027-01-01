//! Admission lives with the conversation task. Dropping a front-end receiver
//! cannot free a running job's slot or leave a completed job marked live.
use super::*;
use crate::activity::{ActivityStore, RunLease, RunOutcome};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) struct Admission {
    _project: OwnedSemaphorePermit,
    _process: tokio::sync::SemaphorePermit<'static>,
    lease: Option<RunLease>,
    closing: Option<JoinHandle<Result<()>>>,
}

impl Admission {
    async fn acquire(conversation: &Conversation, cancel: &CancellationToken) -> Result<Self> {
        static PROCESS: Semaphore = Semaphore::const_new(32);
        let engine = &conversation.engine;
        let busy = "Too many active prompts. Wait for a run to finish and retry.";
        let project = engine
            .inner
            .activity_slots
            .clone()
            .try_acquire_owned()
            .context(busy)?;
        let process = PROCESS.try_acquire().context(busy)?;
        let lease = if engine.inner.ephemeral_sessions {
            None
        } else {
            let path = engine.cwd().to_owned();
            let session = conversation.session_id();
            let store = ActivityStore::new(engine.home());
            let cancel = cancel.clone();
            Some(
                tokio::task::spawn_blocking(move || {
                    store.admit_cancellable(&path, &session, &cancel)
                })
                .await
                .context("Activity worker stopped")??,
            )
        };
        Ok(Self {
            _project: project,
            _process: process,
            lease,
            closing: None,
        })
    }

    pub(super) fn activate(&mut self, conv: &Conversation, emitter: &Emitter) {
        if conv.engine.mutation_policy() != MutationPolicy::Queue {
            return;
        }
        let session = conv.session_id();
        let reviews = &conv.engine.inner.reviews;
        reviews.begin(
            &session,
            conv.engine.ssh_workspace(),
            self.lease.as_ref().map(RunLease::id),
        );
        let (count, leases) = reviews.retire_superseded(&session, conv.engine.mutation_queue());
        if count > 0 {
            let label = if count == 1 { "review" } else { "reviews" };
            emitter.receipt(AgentEvent::Warning(format!(
                "Starting a new run closed {count} pending {label} from the previous run."
            )));
        }
        if !leases.is_empty() {
            // Join cleanup before terminal status, without waiting on a disk
            // lock between the final continuation check and dispatch.
            self.closing = Some(tokio::task::spawn_blocking(move || {
                let mut failure = None;
                for lease in leases {
                    if let Err(error) = lease.finish(RunOutcome::Completed) {
                        failure = Some(error);
                    }
                }
                failure.map_or(Ok(()), Err)
            }));
        }
    }

    pub(super) async fn finish(self, outcome: RunOutcome, emitter: &Emitter) {
        if let Some(closing) = self.closing
            && let Err(error) = closing.await.map_err(anyhow::Error::from).and_then(|r| r)
        {
            emitter.receipt(AgentEvent::Warning(format!(
                "Could not close previous reviews · {error:#}"
            )));
        }
        let mut outcome = outcome;
        if let Some(lease) = self.lease {
            let result = tokio::task::spawn_blocking(move || lease.finish(outcome))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
            if let Err(error) = result {
                outcome = RunOutcome::Interrupted;
                emitter.receipt(AgentEvent::Warning(format!(
                    "Could not finish activity · {error:#}"
                )));
            }
        }
        emitter.receipt(AgentEvent::ActivityFinished(outcome));
    }
}

impl Conversation {
    /// An outer error ends the reserved conversation without publishing a
    /// provider start or invalidating the previous run's approval.
    pub(super) async fn admit(
        &self,
        cancel: &CancellationToken,
        emitter: &Emitter,
        continuation: Option<&str>,
    ) -> Result<Option<Admission>, ()> {
        if !self.engine.inner.desktop_activity {
            return Ok(None);
        }
        let admission = Admission::acquire(self, cancel).await;
        let activity = match admission {
            Ok(activity) if !cancel.is_cancelled() => activity,
            other => {
                match other {
                    Ok(activity) => activity.finish(RunOutcome::Cancelled, emitter).await,
                    Err(_) if cancel.is_cancelled() => {
                        emitter.receipt(AgentEvent::ActivityFinished(RunOutcome::Cancelled))
                    }
                    Err(error) => {
                        emitter.receipt(AgentEvent::Warning(format!(
                            "Could not record activity · {error:#}"
                        )));
                        emitter.receipt(AgentEvent::ActivityFinished(RunOutcome::Failed));
                    }
                }
                self.finish_run(emitter, false);
                return Err(());
            }
        };
        let id = activity.lease.as_ref().map(RunLease::id);
        if let Some(id) = id {
            emitter.receipt(AgentEvent::ActivityStarted(id.to_owned()));
        }
        if let Some(change) = continuation
            && let Err(error) = self.check_reserved_change(change).await
        {
            emitter.receipt(AgentEvent::Warning(format!("Cannot continue · {error:#}")));
            activity.finish(RunOutcome::Failed, emitter).await;
            self.finish_run(emitter, false);
            return Err(());
        }
        Ok(Some(activity))
    }

    pub(super) async fn check_reserved_change(&self, change: &str) -> Result<()> {
        self.engine
            .mutation_queue()
            .verify_applied(change)
            .await
            .map_err(anyhow::Error::msg)?;
        self.engine.inner.reviews.check_continuation(self, change)
    }

    pub(super) async fn finish_activity(
        &self,
        activity: Option<Admission>,
        outcome: RunOutcome,
        emitter: &Emitter,
    ) {
        if let Some(activity) = activity {
            activity.finish(outcome, emitter).await;
        }
        self.finish_run(emitter, true);
    }
}
