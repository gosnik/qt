//! One lease per pending decision. Persist only opaque ownership and an
//! evidence digest. On restart the user must request a fresh proposal.
mod authority;
use crate::{
    activity::{ActivityStore, RunLease, RunOutcome},
    provider::ModelRef,
    tools::{MutationQueue, PendingMutation},
};
use anyhow::{Context, Result, ensure};
pub(crate) use authority::Approval;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path, sync::Mutex};

#[derive(serde::Serialize, serde::Deserialize)]
pub struct DecisionOwner {
    pub session: String,
    pub run: String,
    pub request: String,
    /// A mutation-N label is only local to one queue. Decisions from older
    /// hosts remain inspectable but cannot mint an approval on restart.
    #[serde(default)]
    pub changeset_id: String,
    /// Display provenance only. Never use this field to grant permission.
    #[serde(default)]
    pub origin: String,
    pub version: String,
}

pub(crate) struct Reviews {
    origin: String,
    state: Mutex<State>,
}

impl Default for Reviews {
    fn default() -> Self {
        Self {
            origin: format!("{:032x}", rand::random::<u128>()),
            state: Mutex::default(),
        }
    }
}
#[derive(Default)]
struct State {
    policy: authority::Policy,
    runs: HashMap<String, String>,
    remotes: HashMap<String, std::sync::Weak<crate::ssh::SshWorkspace>>,
    requests: HashMap<String, Review>,
}
struct Review {
    owner: DecisionOwner,
    model: Option<ModelRef>,
    tool: String,
    leaf: Option<String>,
    lease: Option<RunLease>,
    applied: bool,
}

fn version(m: &PendingMutation, queue: &MutationQueue) -> Result<String> {
    let bytes = serde_json::to_vec(&(m, queue.base_revision(&m.id)))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

enum ReviewPhase {
    Idle,
    Commit,
    ReservedContinuation,
}

impl Reviews {
    pub fn begin(
        &self,
        session: &str,
        remote: Option<std::sync::Arc<crate::ssh::SshWorkspace>>,
        activity_id: Option<&str>,
    ) {
        let mut state = self.state.lock().unwrap();
        if let Some(remote) = remote {
            state
                .remotes
                .insert(session.to_owned(), std::sync::Arc::downgrade(&remote));
        } else {
            state.remotes.remove(session);
        }
        state.runs.insert(
            session.to_owned(),
            activity_id
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{:032x}", rand::random::<u128>())),
        );
    }

    /// Only remove still-pending proposals. An approval already in progress
    /// owns its own cleanup, and completed changes remain available to Undo.
    pub(crate) fn retire_superseded(
        &self,
        session: &str,
        queue: &MutationQueue,
    ) -> (usize, Vec<RunLease>) {
        let mut state = self.state.lock().unwrap();
        let Some(current) = state.runs.get(session).cloned() else {
            return (0, vec![]);
        };
        let mut leases = Vec::new();
        let mut count = 0;
        state.requests.retain(|id, review| {
            if review.owner.session == session
                && review.owner.run != current
                && !review.applied
                && queue.reject(id)
            {
                if let Some(lease) = review.lease.take() {
                    leases.push(lease);
                }
                count += 1;
                false
            } else {
                true
            }
        });
        (count, leases)
    }

    pub(crate) fn current_applied(&self, session: &str, id: &str) -> bool {
        let state = self.state.lock().unwrap();
        state.requests.get(id).is_some_and(|r| {
            r.applied && r.owner.session == session && state.runs.get(session) == Some(&r.owner.run)
        })
    }

    pub fn track(
        &self,
        store: Option<ActivityStore>,
        cwd: &Path,
        queue: &MutationQueue,
        session: &str,
        model: Option<ModelRef>,
        id: &str,
    ) -> Result<()> {
        let Some(m) = queue.find(id) else {
            return Ok(());
        };
        if queue.session(id).as_deref() != Some(session) {
            return Ok(());
        }
        let run = {
            let state = self.state.lock().unwrap();
            if state.requests.contains_key(id) {
                return Ok(());
            }
            state
                .runs
                .get(session)
                .context("Missing requesting run")?
                .clone()
        };
        self.bind_project(cwd)?;
        let owner = DecisionOwner {
            session: session.into(),
            run,
            request: id.into(),
            origin: self.origin.clone(),
            changeset_id: format!("{:032x}", rand::random::<u128>()),
            version: version(&m, queue)?,
        };
        let lease = store
            .map(|store| store.begin(cwd, &serde_json::to_string(&owner)?))
            .transpose()?;
        self.state.lock().unwrap().requests.insert(
            id.into(),
            Review {
                owner,
                model,
                tool: m.tool_name,
                leaf: None,
                lease,
                applied: false,
            },
        );
        Ok(())
    }

    pub fn finish(&self, session: &str, leaf: Option<&str>) {
        let mut state = self.state.lock().unwrap();
        let Some(run) = state.runs.get(session).cloned() else {
            return;
        };
        for review in state.requests.values_mut().filter(|r| r.owner.run == run) {
            review.leaf = leaf.map(str::to_owned);
        }
    }

    pub fn validate(
        &self,
        conversation: &crate::Conversation,
        queue: &MutationQueue,
        id: &str,
        pending: Option<&PendingMutation>,
    ) -> Result<()> {
        self.validate_thread(conversation, id, pending, ReviewPhase::Idle)?;
        if let Some(m) = pending {
            let state = self.state.lock().unwrap();
            if let Some(r) = state.requests.get(id) {
                ensure!(
                    !r.applied && version(m, queue)? == r.owner.version,
                    "Proposal changed. Review a fresh request."
                );
            }
        }
        Ok(())
    }

    /// Called only for an already reserved continuation, before publishing
    /// its run identity. All the original review evidence must still match.
    pub(crate) fn check_continuation(
        &self,
        conversation: &crate::Conversation,
        id: &str,
    ) -> Result<()> {
        self.validate_thread(conversation, id, None, ReviewPhase::ReservedContinuation)
    }

    fn validate_thread(
        &self,
        conversation: &crate::Conversation,
        id: &str,
        pending: Option<&PendingMutation>,
        phase: ReviewPhase,
    ) -> Result<()> {
        let session = conversation.session_id();
        let model = conversation.model();
        let tools = conversation.active_tools();
        let leaf = conversation.leaf_id();
        ensure!(
            matches!(phase, ReviewPhase::ReservedContinuation) || !conversation.is_running(),
            "Wait for the requesting thread to finish"
        );
        let state = self.state.lock().unwrap();
        let Some(r) = state.requests.get(id) else {
            // Non-agent callers can enqueue directly without a tool call.
            ensure!(
                pending.is_some_and(|m| m.call_id.is_none()),
                "Request has no verified run"
            );
            return Ok(());
        };
        ensure!(
            r.owner.session == session
                && state.runs.get(&session) == Some(&r.owner.run)
                && r.leaf == leaf,
            "Thread changed. Request a fresh proposal."
        );
        ensure!(
            model == r.model && tools.contains(&r.tool),
            "The requesting provider or permissions changed"
        );
        let remote = conversation.engine().ssh_workspace();
        ensure!(
            match (state.remotes.get(&session), remote) {
                (None, None) => true,
                (Some(old), Some(new)) => old.ptr_eq(&std::sync::Arc::downgrade(&new)),
                _ => false,
            },
            "The remote workspace changed"
        );
        if pending.is_none() && !matches!(phase, ReviewPhase::Commit) {
            ensure!(r.applied, "This change is no longer applied");
        } else {
            ensure!(!r.applied, "This change has already been applied");
        }
        Ok(())
    }

    pub fn issued(&self, owner: &DecisionOwner) -> bool {
        owner.origin == self.origin
    }

    pub fn label(&self, id: &str) -> Option<String> {
        let state = self.state.lock().unwrap();
        let r = state.requests.get(id)?;
        Some(format!(
            "Run {} · change {} · version {}",
            &r.owner.run[..8],
            &r.owner.changeset_id[..8],
            &r.owner.version[..8]
        ))
    }

    pub fn resolve(&self, id: &str, applied: bool) -> Result<()> {
        let lease = {
            let mut state = self.state.lock().unwrap();
            if applied {
                state.requests.get_mut(id).and_then(|r| {
                    r.applied = true;
                    r.lease.take()
                })
            } else {
                state.requests.remove(id).and_then(|r| r.lease)
            }
        };
        if let Some(lease) = lease {
            lease.finish(RunOutcome::Completed)?
        }
        Ok(())
    }

    pub fn applied(&self, session: &str) -> Vec<String> {
        let state = self.state.lock().unwrap();
        let mut ids: Vec<_> = state
            .requests
            .iter()
            .filter(|(_, r)| r.applied && r.owner.session == session)
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort_by_key(|id| {
            std::cmp::Reverse(
                id.trim_start_matches("mutation-")
                    .parse::<u64>()
                    .unwrap_or_default(),
            )
        });
        ids
    }
}
