//! A bounded projection of the retained lifecycle journal. No extra writes,
//! message bodies, proposal versions or tool arguments.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivitySpan {
    pub project_id: String,
    pub id: String,
    pub session: Option<String>,
    /// Only a decision has a parent. Never join across project identities.
    pub parent: Option<String>,
    pub started_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    /// None denotes an authoritative live lease, never a guessed open end.
    pub outcome: Option<RunOutcome>,
}

impl Journal {
    pub(in crate::activity) fn timeline(
        &self,
        projects: &HashMap<String, PathBuf>,
        decisions: bool,
    ) -> Vec<ActivitySpan> {
        let mut spans = HashMap::<&str, ActivitySpan>::new();
        let mut seen = std::collections::HashSet::new();
        let mut expected = self.sequence;
        // Work backwards so a retained end is useful even after its start
        // ages out. Never pair observations through a discontinuity.
        for event in self.events.iter().rev().take(HISTORY) {
            if expected == 0
                || event.sequence != expected
                || event.schema_version != VERSION
                || !valid_run_id(&event.event_id)
                || !seen.insert(&event.event_id)
            {
                break;
            }
            expected -= 1;
            let Some(project) = event
                .project_id
                .as_ref()
                .filter(|id| projects.contains_key(*id))
            else {
                continue;
            };
            let Some(action) =
                event
                    .kind
                    .strip_prefix(if decisions { "decision." } else { "run." })
            else {
                continue;
            };
            let outcome = match action {
                "started" => None,
                "completed" => Some(RunOutcome::Completed),
                "failed" => Some(RunOutcome::Failed),
                "interrupted" => Some(RunOutcome::Interrupted),
                "cancelled" => Some(RunOutcome::Cancelled),
                _ => continue,
            };
            let Ok(time) = chrono::DateTime::parse_from_rfc3339(&event.occurred_at) else {
                continue;
            };
            if !valid_run_id(&event.activity_id) {
                continue;
            }
            let parent = decisions.then(|| event.correlation_id.clone());
            let span = spans
                .entry(&event.activity_id)
                .or_insert_with(|| ActivitySpan {
                    project_id: project.clone(),
                    id: event.activity_id.clone(),
                    session: None,
                    parent: parent.clone(),
                    started_ms: None,
                    ended_ms: outcome.map(|_| time.timestamp_millis()),
                    outcome,
                });
            if outcome.is_none()
                && span.started_ms.is_none()
                && span.project_id == *project
                && span.parent == parent
                && span
                    .ended_ms
                    .is_none_or(|end| time.timestamp_millis() <= end)
            {
                span.started_ms = Some(time.timestamp_millis());
            }
        }
        for record in &self.records {
            // A long-running activity may outlive the entire transition ring.
            // It is still live, but there is no retained start to plot.
            if record.state == State::Running
                && !spans.contains_key(record.id.as_str())
                && let Some(project) = record
                    .project_identity
                    .as_ref()
                    .filter(|id| projects.contains_key(*id))
            {
                let parent = if decisions {
                    let Ok(owner) =
                        serde_json::from_str::<crate::decisions::DecisionOwner>(&record.session)
                    else {
                        continue;
                    };
                    Some(owner.run)
                } else {
                    None
                };
                spans.insert(
                    &record.id,
                    ActivitySpan {
                        project_id: project.clone(),
                        id: record.id.clone(),
                        session: None,
                        parent,
                        started_ms: None,
                        ended_ms: None,
                        outcome: None,
                    },
                );
            }
            if let Some(span) = spans.get_mut(record.id.as_str())
                && record.project_identity.as_ref() == Some(&span.project_id)
                && (span.outcome.is_some() || record.state == State::Running)
            {
                span.session = if decisions {
                    serde_json::from_str::<crate::decisions::DecisionOwner>(&record.session)
                        .ok()
                        .filter(|o| Some(&o.run) == span.parent.as_ref())
                        .map(|o| o.session)
                } else {
                    Some(record.session.clone())
                };
            }
        }
        spans
            .into_values()
            .filter(|s| s.outcome.is_some() || s.session.is_some())
            .collect()
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::activity::{ActivityStore, AgentHome, ProjectStore};
    use std::fs;

    #[test]
    fn retained_decisions_link_to_parent_after_record_removal() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = AgentHome::new(tmp.path().join("home"));
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        let runs = ActivityStore::new(&home);
        let decisions = ActivityStore::decisions(&home);
        let run = runs.begin(&project, "session")?;
        let parent = run.id().to_owned();
        let owner = serde_json::to_string(&serde_json::json!({
            "session":"session","run":parent,"request":"request","version":"v1"
        }))?;
        let decision = decisions.begin(&project, &owner)?;
        let id = decision.id().to_owned();
        let live = decisions.snapshot(None)?;
        let span = live.timeline.iter().find(|s| s.id == id).unwrap();
        assert_eq!(span.parent.as_deref(), Some(parent.as_str()));
        assert_eq!(span.session.as_deref(), Some("session"));
        assert!(span.outcome.is_none());
        decision.finish(RunOutcome::Completed)?;
        let completed = decisions.snapshot(None)?;
        let span = completed.timeline.iter().find(|s| s.id == id).unwrap();
        assert_eq!(span.parent.as_deref(), Some(parent.as_str()));
        assert_eq!(span.outcome, Some(RunOutcome::Completed));
        assert!(span.started_ms.is_some() && span.ended_ms.is_some());
        assert!(!decisions.read_journal()?.records.iter().any(|r| r.id == id));
        run.finish(RunOutcome::Failed)?;
        runs.dismiss(&project, "session", &parent)?;
        let dismissed = runs.snapshot(None)?;
        let span = dismissed.timeline.iter().find(|s| s.id == parent).unwrap();
        assert_eq!(span.outcome, Some(RunOutcome::Failed));
        assert!(span.started_ms.is_some() && span.ended_ms.is_some());
        assert!(dismissed.attention.is_empty());
        Ok(())
    }

    #[test]
    fn rollover_keeps_terminal_and_corruption_fails_closed() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = AgentHome::new(tmp.path().join("home"));
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        let store = ActivityStore::new(&home);
        let old = store.begin(&project, "old")?;
        let id = old.id().to_owned();
        for _ in 0..HISTORY / 2 {
            store
                .begin(&project, "other")?
                .finish(RunOutcome::Completed)?;
        }
        let live = store.snapshot(None)?;
        let span = live.timeline.iter().find(|s| s.id == id).unwrap();
        assert_eq!(span.session.as_deref(), Some("old"));
        assert!(span.started_ms.is_none() && span.ended_ms.is_none() && span.outcome.is_none());
        old.finish(RunOutcome::Cancelled)?;
        let snapshot = store.snapshot(None)?;
        let span = snapshot.timeline.iter().find(|s| s.id == id).unwrap();
        assert_eq!(span.outcome, Some(RunOutcome::Cancelled));
        assert!(span.started_ms.is_none() && span.ended_ms.is_some());
        let original = fs::read(store.index_path())?;
        fs::write(store.index_path(), b"{broken")?;
        assert!(store.snapshot(None).is_err());
        assert_eq!(fs::read(store.index_path())?, b"{broken");
        fs::write(store.index_path(), original)?;
        assert!(store.snapshot(None)?.timeline.iter().any(|s| s.id == id));
        Ok(())
    }

    #[test]
    fn replacement_project_and_legacy_unidentified_events_do_not_join() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = AgentHome::new(tmp.path().join("home"));
        let project = tmp.path().join("project");
        fs::create_dir(&project)?;
        if fs::metadata(&project)?.created().is_err() {
            return Ok(());
        }
        let store = ActivityStore::new(&home);
        let run = store.begin(&project, "original")?;
        let id = run.id().to_owned();
        run.finish(RunOutcome::Failed)?;
        fs::rename(&project, tmp.path().join("original"))?;
        fs::create_dir(&project)?;
        let replacement = ProjectStore::new(&home).identity(&project)?;
        assert!(!store.snapshot(None)?.timeline.iter().any(|s| s.id == id));
        let mut journal = store.read_journal()?;
        for event in &mut journal.events {
            event.project_id = None;
        }
        let projects = HashMap::from([(replacement, project)]);
        assert!(journal.timeline(&projects, false).is_empty());
        Ok(())
    }
}
