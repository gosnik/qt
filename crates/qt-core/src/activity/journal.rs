mod timeline;
use super::*;
use std::collections::VecDeque;
pub use timeline::ActivitySpan;

const HISTORY: usize = 128;
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveRun {
    pub project: PathBuf,
    pub session: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityCursor {
    stream: String,
    sequence: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub event_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub project_id: Option<String>,
    pub activity_id: String,
    pub sequence: u64,
    pub occurred_at: String,
    pub correlation_id: String,
    pub schema_version: u32,
    pub payload: serde_json::Value,
}

/// The snapshot is always authoritative, including changes to project visibility
/// between two reads of the same sequence. None means replace without replay.
#[derive(Debug)]
pub struct ActivitySnapshot {
    pub timeline: Vec<ActivitySpan>,
    pub live: Vec<LiveRun>,
    pub attention: Vec<RecoveredRun>,
    pub cursor: ActivityCursor,
    pub updates: Option<Vec<ActivityEvent>>,
    pub dismissed: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Journal {
    schema_version: u32,
    stream: String,
    sequence: u64,
    pub records: Vec<Record>,
    events: VecDeque<ActivityEvent>,
}

impl Journal {
    pub fn parse(text: &str) -> Result<Self> {
        let journal: Self = if text.trim().is_empty() || text.trim_start().starts_with('[') {
            let records: Vec<Record> = if text.trim().is_empty() {
                vec![]
            } else {
                serde_json::from_str(text)?
            };
            Self {
                schema_version: VERSION,
                stream: run_id(),
                sequence: records.iter().map(|r| r.sequence).max().unwrap_or_default(),
                records,
                events: VecDeque::new(),
            }
        } else {
            serde_json::from_str(text)?
        };
        if journal.schema_version != VERSION
            || !valid_run_id(&journal.stream)
            || journal
                .records
                .iter()
                .any(|r| !valid_run_id(&r.id) || r.sequence > journal.sequence)
        {
            bail!("unsupported or invalid activity journal");
        }
        Ok(journal)
    }

    pub fn append(&mut self, index: usize, relocated: bool, decision: bool) -> Result<()> {
        let record = &mut self.records[index];
        self.sequence = self
            .sequence
            .checked_add(1)
            .context("invalid activity sequence")?;
        let action = if relocated {
            "relocated"
        } else {
            match record.state {
                State::Running => {
                    record.sequence = self.sequence;
                    "started"
                }
                State::Completed => "completed",
                State::Failed => "failed",
                State::Interrupted => "interrupted",
                State::Cancelled => "cancelled",
                State::Dismissed => "dismissed",
            }
        };
        let stream = if decision { "decision" } else { "run" };
        let correlation_id = decision
            .then(|| serde_json::from_str::<crate::decisions::DecisionOwner>(&record.session).ok())
            .flatten()
            .map(|owner| owner.run)
            .unwrap_or_else(|| record.id.clone());
        self.events.push_back(ActivityEvent {
            event_id: run_id(),
            kind: format!("{stream}.{action}"),
            project_id: record.project_identity.clone(),
            activity_id: record.id.clone(),
            sequence: self.sequence,
            occurred_at: chrono::Utc::now().to_rfc3339(),
            correlation_id,
            schema_version: VERSION,
            payload: serde_json::json!({"state":record.state}),
        });
        while self.events.len() > HISTORY {
            self.events.pop_front();
        }
        Ok(())
    }

    fn updates(&self, cursor: &ActivityCursor) -> Option<Vec<ActivityEvent>> {
        if self.stream != cursor.stream || cursor.sequence > self.sequence {
            return None;
        }
        let mut next = self.sequence;
        let mut seen = std::collections::HashSet::new();
        let mut updates = Vec::new();
        for event in self.events.iter().rev() {
            if next == cursor.sequence {
                break;
            }
            if event.sequence != next
                || event.schema_version != VERSION
                || !valid_run_id(&event.event_id)
                || !seen.insert(&event.event_id)
            {
                return None;
            }
            updates.push(event.clone());
            next -= 1;
        }
        updates.reverse();
        (next == cursor.sequence).then_some(updates)
    }

    pub fn snapshot(
        self,
        cursor: Option<&ActivityCursor>,
        timeline: Vec<ActivitySpan>,
    ) -> ActivitySnapshot {
        let updates = cursor.and_then(|c| self.updates(c));
        ActivitySnapshot {
            timeline,
            attention: latest_attention(&self.records),
            dismissed: self
                .records
                .iter()
                .filter(|r| r.state == State::Dismissed)
                .map(|r| r.id.clone())
                .collect(),
            live: self
                .records
                .into_iter()
                .filter(|r| r.state == State::Running)
                .map(|r| LiveRun {
                    project: r.project,
                    session: r.session,
                    id: r.id,
                })
                .collect(),
            cursor: ActivityCursor {
                stream: self.stream,
                sequence: self.sequence,
            },
            updates,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_records_and_late_failure_keep_latest_start_authoritative() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path());
        let store = ActivityStore::new(&home);
        let project = temp.path().join("project");
        fs::create_dir_all(&store.directory)?;
        fs::write(
            store.index_path(),
            serde_json::to_vec(&[Record {
                project: project.clone(),
                project_identity: None,
                session: "a".into(),
                id: run_id(),
                state: State::Failed,
                sequence: 42,
            }])?,
        )?;
        let first = store.snapshot(None)?;
        assert_eq!(first.attention.len(), 1);
        let older = store.begin(&project, "a")?;
        let newer = store.begin(&project, "a")?;
        newer.finish(RunOutcome::Completed)?;
        older.finish(RunOutcome::Failed)?;
        let next = store.snapshot(Some(&first.cursor))?;
        assert!(next.attention.is_empty());
        assert_eq!(
            next.updates
                .unwrap()
                .iter()
                .map(|e| e.sequence)
                .collect::<Vec<_>>(),
            [43, 44, 45, 46]
        );
        assert!(
            store
                .snapshot(Some(&next.cursor))?
                .updates
                .unwrap()
                .is_empty()
        );
        assert!(
            store
                .snapshot(Some(&ActivityCursor {
                    sequence: 50,
                    ..next.cursor
                }))?
                .updates
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn readers_resync_after_eviction_and_dropped_decision_leases() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = AgentHome::new(temp.path());
        let store = ActivityStore::decisions(&home);
        let reader = ActivityStore::decisions(&home);
        let project = temp.path().join("project");
        let initial = reader.snapshot(None)?;
        for _ in 0..HISTORY / 2 {
            store.begin(&project, "a")?.finish(RunOutcome::Completed)?;
        }
        let lease = store.begin(&project, "b")?;
        let live = reader.snapshot(Some(&initial.cursor))?;
        assert!(live.updates.is_none());
        assert_eq!(live.live[0].id, lease.id());
        assert_eq!(live.cursor.sequence, HISTORY as u64 + 1);
        drop(lease);
        let interrupted = reader.snapshot(Some(&live.cursor))?;
        assert_eq!(interrupted.updates.unwrap()[0].kind, "decision.interrupted");
        store.dismiss(&project, "b", &interrupted.attention[0].id)?;
        let end = reader.snapshot(Some(&interrupted.cursor))?;
        assert!(end.attention.is_empty() && end.live.is_empty());
        assert_eq!(end.updates.unwrap()[0].kind, "decision.dismissed");
        let journal = store.read_journal()?;
        assert_eq!(journal.events.len(), HISTORY);
        assert!(journal.records.is_empty());
        Ok(())
    }

    #[test]
    fn corrupt_delta_order_or_duplicate_ids_force_snapshot() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = ActivityStore::new(&AgentHome::new(temp.path()));
        let first = store.snapshot(None)?;
        store
            .begin(&temp.path().join("project"), "a")?
            .finish(RunOutcome::Failed)?;
        let mut journal = store.read_journal()?;
        journal.events.swap(0, 1);
        assert!(journal.updates(&first.cursor).is_none());
        journal.events.swap(0, 1);
        journal.events[0].event_id = journal.events[1].event_id.clone();
        let snapshot = journal.snapshot(Some(&first.cursor), vec![]);
        assert!(snapshot.updates.is_none());
        assert_eq!(snapshot.attention[0].outcome, RunOutcome::Failed);
        Ok(())
    }
}
