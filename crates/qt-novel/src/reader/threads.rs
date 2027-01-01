//! Private editorial threads. A beat applies only on descendants of its
//! recorded arrival. Opening an existing checkpoint never rewrites it.
use super::*;
use crate::{
    book::{atomic_write, ensure_no_symlink_components},
    story_ledger::{DecisionRef, Decisions},
    writer_profile::digest,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Arc};

pub(crate) const FILE: &str = ".qt/novelist/story-threads.json";
const MAX: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadPlan {
    pub title: String,
    pub audience: String,
    pub payoff: String,
    pub dependencies: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consequences: Option<ChoiceConsequences>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceConsequences {
    pub immediate: String,
    pub delayed: String,
    pub emotional: String,
    pub thematic: String,
}

impl ChoiceConsequences {
    pub fn has_notes(&self) -> bool {
        self.notes().iter().any(|s| !s.trim().is_empty())
    }
    fn notes(&self) -> [&str; 4] {
        [
            &self.immediate,
            &self.delayed,
            &self.emotional,
            &self.thematic,
        ]
    }
}

/// Replayed from the current rules, never supplied by an editorial draft.
#[derive(Debug)]
pub struct ThreadChoice {
    pub from: String,
    pub from_title: String,
    pub to_title: String,
    pub label: String,
    pub to: String,
    pub effects: Vec<String>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    Open,
    Dormant,
    Resolved,
}

pub enum ThreadAction {
    Open(ThreadPlan),
    Relink {
        id: u64,
        decision: DecisionRef,
    },
    Confirm {
        id: u64,
    },
    Beat {
        id: u64,
        state: ThreadState,
        note: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Anchor {
    pub visit: usize,
    pub scene: String,
    pub path: String,
    pub source: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Beat {
    at: Anchor,
    state: ThreadState,
    note: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Relink {
    decision: DecisionRef,
    beats: usize,
    confirmations: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    plan: ThreadPlan,
    at: Anchor,
    beats: Vec<Beat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    confirmations: Vec<Anchor>,
    // Keep the original plan intact. Reapproval can reuse the same
    // proposal ID with a different revision.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relinks: Vec<Relink>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema: u32,
    records: Vec<Record>,
}

#[derive(Debug)]
pub struct StoryThread {
    pub id: u64,
    pub plan: ThreadPlan,
    pub incoming: Option<Arc<ThreadChoice>>,
    pub opened: usize,
    pub last: usize,
    pub state: ThreadState,
    pub stale: bool,
    pub invalid_decision: bool,
    pub prior_decisions: Vec<DecisionRef>,
    pub stale_since: Option<usize>,
    pub history: Vec<String>,
    pub latest_note: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Pin {
    root: PathBuf,
    at: Anchor,
    revision: Option<String>,
    notebook: String,
    choices: Option<Vec<DecisionRef>>,
}

#[derive(Debug)]
pub struct ThreadBoard {
    pub threads: Vec<StoryThread>,
    pub incoming: Option<Arc<ThreadChoice>>,
    pub at_ending: bool,
    pub legacy: Vec<String>,
    pub decisions: Vec<(DecisionRef, String)>,
    pin: Pin,
}

impl ThreadBoard {
    pub fn includes_decisions(&self) -> bool {
        self.pin.choices.is_some()
    }
    pub fn unresolved_payoffs(&self) -> usize {
        if !self.at_ending {
            return 0;
        }
        self.threads
            .iter()
            .filter(|t| t.incoming.is_some() && !t.stale && t.state != ThreadState::Resolved)
            .count()
    }
}

impl Anchor {
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=4096).contains(&self.visit)
                && !self.scene.is_empty()
                && [&self.path, &self.source]
                    .iter()
                    .all(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit())),
            "Invalid story thread arrival."
        );
        Ok(())
    }
    fn on(&self, path: &[Anchor]) -> bool {
        path.get(self.visit - 1)
            .is_some_and(|a| a.path == self.path && a.scene == self.scene)
    }
}

fn decode(bytes: &[u8]) -> Result<Store> {
    ensure!(bytes.len() <= MAX, "Story threads exceed 2 MiB.");
    let store: Store = serde_json::from_slice(bytes)?;
    ensure!(
        store.schema == 1 && store.records.len() <= 512,
        "Expected up to 512 story threads in schema 1."
    );
    for record in &store.records {
        record.at.validate()?;
        for a in &record.confirmations {
            a.validate()?;
        }
        let plan = &record.plan;
        ensure!(
            !plan.title.trim().is_empty()
                && plan.title.len() <= 256
                && plan.payoff.len() <= 1024
                && plan.audience.len() <= 256
                && plan.dependencies.len() <= 1024,
            "Enter a title up to 256 bytes. Keep audience within 256 bytes and payoff and dependencies within 1 KiB each."
        );
        ensure!(
            record.relinks.is_empty() || plan.decision.is_some(),
            "Unlinked thread has decision history."
        );
        let mut counts = (0, 0);
        for link in &record.relinks {
            ensure!(
                (counts.0..=record.beats.len()).contains(&link.beats)
                    && (counts.1..=record.confirmations.len()).contains(&link.confirmations),
                "Invalid thread review history."
            );
            counts = (link.beats, link.confirmations);
        }
        let mut previous = None;
        for r in plan
            .decision
            .iter()
            .chain(record.relinks.iter().map(|link| &link.decision))
        {
            ensure!(previous != Some(r), "Duplicate thread decision.");
            previous = Some(r);
            ensure!(
                r.id > 0
                    && r.revision.len() == 64
                    && r.revision.bytes().all(|c| c.is_ascii_hexdigit())
                    && plan.consequences.is_none(),
                "Invalid thread decision."
            );
        }
        if let Some(c) = &plan.consequences {
            ensure!(
                record.at.visit > 1
                    && !plan.payoff.trim().is_empty()
                    && c.has_notes()
                    && c.notes().iter().all(|s| s.len() <= 1024),
                "A choice needs a payoff and at least one consequence. Keep each note within 1 KiB."
            );
        }
        for beat in &record.beats {
            beat.at.validate()?;
            ensure!(
                beat.at.visit >= record.at.visit
                    && !beat.note.trim().is_empty()
                    && beat.note.len() <= 1024,
                "Add a beat note up to 1 KiB at or after the setup."
            );
        }
    }
    Ok(store)
}
pub(crate) fn validate_bytes(bytes: &[u8]) -> Result<()> {
    decode(bytes).map(drop)
}

fn load(root: &Path) -> Result<(Store, Option<String>)> {
    let path = root.join(FILE);
    ensure_no_symlink_components(&path)?;
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((
            Store {
                schema: 1,
                records: Vec::new(),
            },
            None,
        )),
        Err(e) => Err(e.into()),
        Ok(m) => {
            ensure!(
                m.is_file() && m.len() <= MAX as u64,
                "Expected a regular story thread file up to 2 MiB."
            );
            let text = fs::read_to_string(path)?;
            Ok((decode(text.as_bytes())?, Some(digest(&text))))
        }
    }
}

/// Called while Story Context holds the manuscript snapshot lock. The
/// caller supplies only the eligible prefix. Legacy scene notes lack
/// arrival identity and must never be folded into this projection.
pub(crate) fn planning_threads(
    root: &Path,
    path: &[Anchor],
) -> Result<(Vec<StoryThread>, Option<String>)> {
    let (store, revision) = load(root)?;
    let mut threads = store.project(path, &Decisions::default());
    threads.retain(|thread| !thread.stale);
    Ok((threads, revision))
}

impl Record {
    fn decision(&self) -> Option<&DecisionRef> {
        self.relinks
            .last()
            .map(|r| &r.decision)
            .or(self.plan.decision.as_ref())
    }
}

fn invalid_decision(record: &Record, decisions: &Decisions) -> bool {
    record.decision().is_some_and(|r| {
        decisions
            .resolve(r)
            .is_none_or(|d| d.reveal >= record.at.visit)
    })
}

#[derive(Debug)]
pub struct ThreadImpact {
    pub title: String,
    pub scene: String,
    pub decision: usize,
}

pub(crate) fn affected_threads(root: &Path, decisions: &Decisions) -> Result<Vec<ThreadImpact>> {
    let (store, _) = load(root)?;
    Ok(store
        .records
        .iter()
        .filter(|r| invalid_decision(r, decisions))
        .filter_map(|r| {
            Some(ThreadImpact {
                title: r.plan.title.clone(),
                scene: r.at.scene.clone(),
                decision: r.decision()?.id,
            })
        })
        .collect())
}

impl Store {
    fn project(&self, path: &[Anchor], decisions: &Decisions) -> Vec<StoryThread> {
        let mut threads = Vec::new();
        for (i, record) in self.records.iter().enumerate() {
            if !record.at.on(path) {
                continue;
            }
            let confirmed: BTreeMap<_, _> = record
                .confirmations
                .iter()
                .filter(|a| a.on(path))
                .map(|a| (a.visit, a))
                .collect();
            let stale =
                |a: &Anchor| confirmed.get(&a.visit).copied().unwrap_or(a) != &path[a.visit - 1];
            let opened = record.at.visit;
            let mut plan = record.plan.clone();
            plan.decision = record.decision().cloned();
            let invalid = invalid_decision(record, decisions);
            let mut thread = StoryThread {
                id: i as u64 + 1,
                plan,
                prior_decisions: record
                    .plan
                    .decision
                    .iter()
                    .chain(record.relinks.iter().map(|link| &link.decision))
                    .take(record.relinks.len())
                    .cloned()
                    .collect(),
                incoming: None,
                opened,
                last: opened,
                state: ThreadState::Open,
                stale: stale(&record.at) || invalid,
                invalid_decision: invalid,
                stale_since: stale(&record.at).then_some(opened),
                latest_note: None,
                history: vec![format!("Setup · visit {opened} · {}", record.at.scene)],
            };
            let (old_beats, review_start) = record
                .relinks
                .last()
                .map_or((0, 0), |r| (r.beats, r.confirmations));
            let reviewed: BTreeMap<_, _> = record.confirmations[review_start..]
                .iter()
                .filter(|a| a.on(path))
                .map(|a| (a.visit, a))
                .collect();
            let mut beats = record
                .beats
                .iter()
                .enumerate()
                .filter(|(_, b)| b.at.on(path))
                .collect::<Vec<_>>();
            beats.sort_by_key(|(_, b)| b.at.visit);
            for (index, b) in beats {
                thread.last = b.at.visit;
                // A new link cannot endorse a later resolution that was
                // invisible when the author reviewed the setup.
                if stale(&b.at) || (index < old_beats && !reviewed.contains_key(&b.at.visit)) {
                    thread.stale = true;
                    thread.stale_since.get_or_insert(b.at.visit);
                }
                thread.state = b.state;
                thread.latest_note = Some(b.note.clone());
                thread.history.push(format!(
                    "{:?} · visit {} · {}\n{}",
                    b.state, b.at.visit, b.at.scene, b.note
                ));
            }
            threads.push(thread);
        }
        threads
    }
}

// Legacy notes have scene anchors only. Never infer a resolution before
// the setup, or copy planning data back into those records.
fn notebook_threads(text: &str, path: &[Anchor]) -> Result<Vec<String>> {
    let data: serde_json::Value = serde_json::from_str(text)?;
    let mut visits = BTreeMap::new();
    for a in path {
        visits
            .entry(a.scene.as_str())
            .and_modify(|v: &mut (usize, usize)| v.1 = a.visit)
            .or_insert((a.visit, a.visit));
    }
    let mut lines = Vec::new();
    for item in data["threads"].as_array().into_iter().flatten() {
        let Some((opened, _)) = item["opened_scene"].as_str().and_then(|id| visits.get(id)) else {
            continue;
        };
        let resolved = item["resolved_scene"]
            .as_str()
            .and_then(|id| visits.get(id))
            .filter(|(_, last)| last >= opened);
        let status = match resolved {
            Some((_, last)) => format!("Resolved · visit {last}"),
            None => "Open".to_owned(),
        };
        let title = item["title"].as_str().unwrap_or("Untitled thread");
        if lines.len() >= 512 {
            lines.push("Additional notebook threads omitted.".to_owned());
            break;
        }
        let title = &title[..title.floor_char_boundary(title.len().min(256))];
        lines.push(format!("{title} · setup at visit {opened} · {status}"));
    }
    Ok(lines)
}

impl Reader {
    pub fn story_threads(&self, root: &Path, route: &ReadingRoute) -> Result<ThreadBoard> {
        Self::with_snapshot_lock(root, || self.thread_operation(root, route, false, None))
    }
    /// The host checks Story Context in addition to the thread grants.
    pub fn story_threads_with_decisions(
        &self,
        root: &Path,
        route: &ReadingRoute,
    ) -> Result<ThreadBoard> {
        Self::with_snapshot_lock(root, || self.thread_operation(root, route, true, None))
    }
    pub fn save_thread(
        &self,
        root: &Path,
        route: &ReadingRoute,
        board: &ThreadBoard,
        action: ThreadAction,
    ) -> Result<ThreadBoard> {
        crate::with_book_lock(root, |root| {
            self.thread_operation(
                root,
                route,
                board.pin.choices.is_some(),
                Some((&board.pin, action)),
            )
        })
    }
    fn thread_operation(
        &self,
        root: &Path,
        route: &ReadingRoute,
        include_decisions: bool,
        change: Option<(&Pin, ThreadAction)>,
    ) -> Result<ThreadBoard> {
        self.verify_play_snapshot(root)?;
        let path = route.thread_anchors(self)?;
        let at = path.last().context("Missing setup visit")?.clone();
        let visits = route.history(self)?;
        let at_ending = visits.last().is_some_and(|v| {
            v.offered.is_empty()
                && match &self.structure {
                    Some(g) => g.endings.contains(v.scene),
                    None => self.book.scenes.last().is_some_and(|s| s.id == v.scene),
                }
        });
        // Share the replay between multiple promises at a single arrival.
        let titles: BTreeMap<_, _> = self.scene_titles().collect();
        let mut choices = BTreeMap::new();
        let mut arrival = |visit: usize| -> Option<Arc<ThreadChoice>> {
            if !route.is_branching() {
                return None;
            }
            let from = visits.get(visit.checked_sub(2)?)?;
            let action = from.chosen?;
            let to = visits.get(visit - 1)?;
            Some(
                choices
                    .entry(visit)
                    .or_insert_with(|| {
                        Arc::new(ThreadChoice {
                            from: from.scene.to_owned(),
                            from_title: titles
                                .get(from.scene)
                                .copied()
                                .unwrap_or(from.scene)
                                .into(),
                            to_title: titles.get(to.scene).copied().unwrap_or(to.scene).into(),
                            label: action.label.to_owned(),
                            to: to.scene.to_owned(),
                            effects: to.effects.iter().map(ToString::to_string).collect(),
                        })
                    })
                    .clone(),
            )
        };
        let incoming = arrival(at.visit);
        let notes = facts::read_notebook(root)?;
        let legacy = notebook_threads(&notes, &path)?;
        let (mut store, revision) = load(root)?;
        let linked = include_decisions && self.structure.is_none();
        let decisions = if linked {
            Decisions::at(root, &self.book, at.visit, i32::MAX)?
        } else {
            Decisions::default()
        };
        let mut pin = Pin {
            choices: linked.then(|| decisions.choices().map(|d| d.reference.clone()).collect()),
            root: root.to_owned(),
            at: at.clone(),
            revision,
            notebook: digest(&notes),
        };
        if let Some((expected, action)) = change {
            ensure!(
                expected == &pin,
                "Thread, decision, notebook or route changed. Reload threads."
            );
            match action {
                ThreadAction::Open(plan) => {
                    if let Some(r) = &plan.decision {
                        ensure!(
                            decisions.resolve(r).is_some_and(|d| d.reveal < at.visit),
                            "Choose a current reader decision revealed by this visit."
                        );
                    }
                    ensure!(
                        plan.consequences.is_none() || incoming.is_some(),
                        "Follow a story choice before planning its consequences."
                    );
                    ensure!(
                        !store
                            .project(&path, &decisions)
                            .iter()
                            .any(|t| t.plan.title.trim() == plan.title.trim()),
                        "This thread already exists on this path."
                    );
                    store.records.push(Record {
                        at,
                        plan,
                        beats: Vec::new(),
                        confirmations: Vec::new(),
                        relinks: Vec::new(),
                    });
                }
                ThreadAction::Relink { id, decision } => {
                    let record = usize::try_from(id)
                        .ok()
                        .and_then(|id| id.checked_sub(1))
                        .and_then(|i| store.records.get_mut(i))
                        .context("Unknown thread.")?;
                    ensure!(
                        linked
                            && record.at.visit == at.visit
                            && record.at.on(&path)
                            && invalid_decision(record, &decisions),
                        "Review a changed decision at the original setup visit."
                    );
                    ensure!(
                        decisions
                            .resolve(&decision)
                            .is_some_and(|d| d.reveal < at.visit),
                        "Choose an approved reader decision revealed by the setup."
                    );
                    record.relinks.push(Relink {
                        decision,
                        beats: record.beats.len(),
                        confirmations: record.confirmations.len(),
                    });
                }
                ThreadAction::Confirm { id } => {
                    ensure!(
                        store.project(&path, &decisions).iter().any(|t| t.id == id
                            && !t.invalid_decision
                            && t.stale_since == Some(at.visit)),
                        "Return to the first changed visit before confirming this thread."
                    );
                    store.records[id as usize - 1].confirmations.push(at);
                }
                ThreadAction::Beat { id, state, note } => {
                    let thread = store
                        .project(&path, &decisions)
                        .into_iter()
                        .find(|t| t.id == id)
                        .context("Thread unavailable on this path.")?;
                    ensure!(
                        !thread.stale,
                        "Review the changed source before adding a beat."
                    );
                    store.records[id as usize - 1]
                        .beats
                        .push(Beat { at, state, note });
                }
            }
            let text = serde_json::to_string_pretty(&store)?;
            validate_bytes(text.as_bytes())?;
            atomic_write(&root.join(FILE), text.as_bytes())?;
            pin.revision = Some(digest(&text));
        }
        let mut threads = store.project(&path, &decisions);
        for thread in &mut threads {
            if thread.plan.consequences.is_some() {
                thread.incoming = arrival(thread.opened);
            }
        }
        Ok(ThreadBoard {
            decisions: decisions
                .choices()
                .map(|d| {
                    (
                        d.reference.clone(),
                        format!("#{} · {} = {}", d.reference.id, d.property, d.value),
                    )
                })
                .collect(),
            threads,
            incoming,
            at_ending,
            legacy,
            pin,
        })
    }
}
