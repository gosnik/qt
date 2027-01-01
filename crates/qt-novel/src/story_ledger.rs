//! Author-reviewed changes to linear story state. The append-only record is
//! authoritative. Projections are disposable and never written into prose.
use crate::{
    Book, Scene, StoryStructure,
    book::{atomic_write, ensure_no_symlink_components},
    writer_profile::digest,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

mod impact;
pub use impact::{Drift, LibraryImpact, RevisionImpact, Transition};
mod passages;
pub use passages::{Comparison, Passage};
mod decisions;
pub use decisions::{Decision, DecisionRef, Decisions};
mod evidence;
pub use evidence::Reference;
use evidence::{Catalog, Pin};
mod route;
pub use route::RouteDecision;
pub(crate) use route::route_decisions;
mod arrival;
pub(crate) use arrival::arrival_values;
pub use arrival::{ArrivalItem, ArrivalReview};

pub const FILE: &str = ".qt/novelist/story-ledger.json";
const MAX: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum Audience {
    Author,
    World,
    #[default]
    Reader,
    Character(String),
    Narrator(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub property: String,
    pub value: String,
    pub day: i32,
    pub audience: Audience,
    pub scene: String,
    pub span: [usize; 2],
    pub revision: String,
    pub reveal: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub change: Change,
    pub previous: Option<usize>,
    source_position: usize,
    source_day: i32,
    reveal_position: usize,
    reveal_day: i32,
    reveal_revision: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pins: Vec<Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    baseline: Option<passages::Baseline>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Pending,
    Approved,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Action {
    Stage(Box<Proposal>),
    Decide { id: usize, status: Status },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    actor: String,
    time: String,
    action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    schema: u32,
    events: Vec<Event>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    arrivals: Vec<arrival::Event>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: usize,
    pub proposal: Proposal,
    pub status: Status,
    pub stale: bool,
    pub drift: Vec<Drift>,
    pub changed: String,
    pub decision: usize,
}

#[derive(Clone, Debug)]
pub struct Review {
    catalog: Catalog,
    root: PathBuf,
    ledger: Ledger,
    items: Vec<Item>,
}

impl Proposal {
    pub fn compared_version(&self) -> Option<&crate::Snapshot> {
        self.baseline.as_ref().map(|b| &b.version)
    }

    pub fn references(&self) -> impl Iterator<Item = &Reference> {
        self.pins.iter().map(|p| &p.reference)
    }
}

impl Review {
    pub fn references(&self) -> impl Iterator<Item = &Reference> {
        self.catalog.entries.keys()
    }
    pub fn characters(&self) -> &BTreeMap<String, String> {
        &self.catalog.characters
    }
    pub fn changed_reference<'a>(&self, item: &'a Item) -> Option<&'a Reference> {
        item.proposal
            .pins
            .iter()
            .find(|pin| self.catalog.entries.get(&pin.reference) != Some(&pin.revision))
            .map(|pin| &pin.reference)
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }
    /// Local author inspection only; compares adjacent approved changes within
    /// the same disclosure and chronology scope without modifying the ledger.
    pub fn possible_conflicts(&self) -> Vec<(&Item, &Item)> {
        let mut latest = BTreeMap::new();
        let mut conflicts = Vec::new();
        for item in self
            .items
            .iter()
            .filter(|item| item.status == Status::Approved && !item.stale)
        {
            let change = &item.proposal.change;
            let key = (
                &change.property,
                &change.audience,
                &change.scene,
                &change.reveal,
                change.day,
            );
            if let Some(previous) = latest.insert(key, item) {
                let previous: &Item = previous;
                if previous.proposal.change.value != change.value {
                    conflicts.push((previous, item));
                }
            }
        }
        conflicts
    }

    /// Author inspection only. Returns the state of each audience independently
    /// from this loaded revision. Writing requests recheck the files on disk.
    pub fn inspect(&self, count: usize, day: i32) -> Vec<&Item> {
        let mut states = BTreeMap::new();
        let mut eligible = std::collections::BTreeSet::new();
        for item in &self.items {
            let p = &item.proposal;
            let c = &p.change;
            if item.status != Status::Approved
                || item.stale
                || p.reveal_position >= count
                || c.day > day
                || p.previous.is_some_and(|id| !eligible.contains(&id))
            {
                continue;
            }
            eligible.insert(item.id);
            states
                .entry((&c.audience, &c.property))
                .and_modify(|old: &mut &Item| {
                    if (old.proposal.change.day, old.id) < (c.day, item.id) {
                        *old = item;
                    }
                })
                .or_insert(item);
        }
        states.into_values().collect()
    }
    pub fn revision(&self) -> usize {
        self.ledger.events.len()
    }

    /// A proposal cites the exact saved selection. Only the author's edited
    /// value is retained, never a second copy of the surrounding source.
    pub fn stage(&self, root: &Path, book: &Book, change: Change, excerpt: &str) -> Result<Self> {
        self.stage_with_reference(root, book, change, excerpt, None)
    }

    pub fn stage_with_reference(
        &self,
        root: &Path,
        book: &Book,
        change: Change,
        excerpt: &str,
        evidence: Option<Reference>,
    ) -> Result<Self> {
        self.stage_group(root, book, vec![(change, evidence)], Some(excerpt), None)
    }

    pub fn stage_passages(
        &self,
        root: &Path,
        book: &Book,
        comparison: &Comparison,
        changes: Vec<(Change, Option<Reference>)>,
    ) -> Result<Self> {
        self.stage_group(root, book, changes, None, Some(comparison))
    }

    fn stage_group(
        &self,
        root: &Path,
        book: &Book,
        changes: Vec<(Change, Option<Reference>)>,
        excerpt: Option<&str>,
        comparison: Option<&Comparison>,
    ) -> Result<Self> {
        ensure!(
            (1..=64).contains(&changes.len()),
            "Select between one and 64 proposals."
        );
        self.commit(root, book, |items, catalog| {
            let baseline = comparison
                .map(|c| c.validate(root, book, &changes))
                .transpose()?;
            let source_position = position(book, &changes[0].0.scene)?;
            let source = &book.scenes[source_position];
            let text = source.read(root)?;
            let revision = digest(&text);
            let mut actions = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for (change, evidence) in changes {
                let pins = self.catalog.pins(&change.audience, evidence.clone())?;
                ensure!(
                    catalog.pins(&change.audience, evidence)? == pins,
                    "Story-bible evidence changed. Reload memory."
                );
                let [start, end] = change.span;
                ensure!(
                    change.scene == source.id
                        && change.revision == revision
                        && start < end
                        && end - start <= 4096
                        && excerpt.is_none_or(|e| !e.trim().is_empty()
                            && e.chars().count() == end - start
                            && text.chars().skip(start).take(end - start).eq(e.chars())),
                    "Selection changed. Select saved evidence again."
                );
                if baseline.is_some() {
                    ensure!(
                        seen.insert((change.audience.clone(),change.property.clone())),
                        "Stage one change per property and audience. Review it before proposing another."
                    );
                    ensure!(
                        !items.iter().any(|item| item.proposal.change == change
                            && item.proposal.pins == pins
                            && !item.stale),
                        "This change is already in review history."
                    );
                }
                let reveal_position = position(book, &change.reveal)?;
                let reveal = &book.scenes[reveal_position];
                let previous = prior(items, &change);
                let proposal = Proposal {
                    change,
                    pins,
                    baseline: baseline.clone(),
                    previous,
                    source_position,
                    reveal_position,
                    source_day: source.day,
                    reveal_day: reveal.day,
                    reveal_revision: if reveal_position == source_position {
                        revision.clone()
                    } else {
                        digest(&reveal.read(root)?)
                    },
                };
                validate_proposal(&proposal)?;
                actions.push(Action::Stage(Box::new(proposal)));
            }
            Ok(actions)
        })
    }

    pub fn decide(&self, root: &Path, book: &Book, id: usize, status: Status) -> Result<Self> {
        self.commit(root, book, |items, _| {
            let item = items
                .iter()
                .find(|x| x.id == id)
                .context("Unknown proposal")?;
            if status == Status::Approved {
                if let Some(base) = &item.proposal.baseline {
                    base.check(root, &item.proposal.change.scene)?;
                }
                ensure!(
                    !item.stale && prior(items, &item.proposal.change) == item.proposal.previous,
                    "Evidence or prior state changed. Stage a fresh proposal."
                );
            }
            Ok(vec![Action::Decide { id, status }])
        })
    }

    fn commit(
        &self,
        root: &Path,
        book: &Book,
        edit: impl FnOnce(&[Item], &Catalog) -> Result<Vec<Action>>,
    ) -> Result<Self> {
        crate::with_book_lock(root, |root| {
            ensure!(self.root == root, "Review belongs to another manuscript");
            check_book(root, book)?;
            let mut ledger = read(root)?;
            let catalog = Catalog::load(root)?;
            let items = self.ledger.materialize(root, book, None, &catalog)?;
            let actions = edit(&items, &catalog)?;
            if ledger != self.ledger {
                // A retry after a lost success response must not append twice.
                ensure!(
                    ledger.events.len() == self.revision() + actions.len()
                        && ledger.events.starts_with(&self.ledger.events)
                        && ledger.events[self.revision()..]
                            .iter()
                            .map(|e| &e.action)
                            .eq(&actions),
                    "Memory revision changed. Reload before reviewing."
                );
            } else {
                ledger
                    .events
                    .extend(actions.into_iter().map(|action| Event {
                        actor: "author".into(),
                        time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        action,
                    }));
                let bytes = serde_json::to_vec_pretty(&ledger)?;
                validate_bytes(&bytes)?;
                atomic_write(&root.join(FILE), &bytes)?;
            }
            review(root, book, ledger)
        })
    }
}

fn position(book: &Book, id: &str) -> Result<usize> {
    book.scenes
        .iter()
        .position(|s| s.id == id)
        .context("Unknown scene in memory change")
}
fn check_book(root: &Path, book: &Book) -> Result<()> {
    ensure!(
        Book::pending_restore(root)?.is_none() && Book::load(root)? == *book,
        "Finish recovery or reload the manuscript first."
    );
    ensure!(
        StoryStructure::load(root)?.is_none(),
        "Use Reader preview for branching stories."
    );
    Ok(())
}
pub fn open(root: &Path, book: &Book) -> Result<Review> {
    crate::Reader::with_snapshot_lock(root, || {
        check_book(root, book)?;
        review(root, book, read(root)?)
    })
}
fn review(root: &Path, book: &Book, ledger: Ledger) -> Result<Review> {
    let catalog = Catalog::load(root)?;
    let items = ledger.materialize(root, book, None, &catalog)?;
    Ok(Review {
        catalog,
        root: root.to_owned(),
        ledger,
        items,
    })
}
fn validate_proposal(p: &Proposal) -> Result<()> {
    let c = &p.change;
    let valid = |s: &str, n: usize| !s.trim().is_empty() && s.trim() == s && s.len() <= n;
    let hash = |h: &str| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit());
    ensure!(
        valid(&c.property, 128)
            && valid(&c.value, 4096)
            && valid(&c.scene, 512)
            && valid(&c.reveal, 512)
            && hash(&c.revision)
            && hash(&p.reveal_revision)
            && p.baseline
                .as_ref()
                .is_none_or(|b| hash(&b.revision) && valid(&b.version.id, 128))
            && p.pins.len() <= 2
            && p.pins.iter().all(|pin| hash(&pin.revision))
            && c.span[0] < c.span[1]
            && c.span[1] - c.span[0] <= 4096,
        "Invalid memory proposal"
    );
    ensure!(
        p.reveal_position >= p.source_position,
        "Choose a reveal at or after the source."
    );
    if let Audience::Character(name) | Audience::Narrator(name) = &c.audience {
        ensure!(
            valid(name, 128 + usize::from(name.starts_with('@'))),
            "Choose a named viewpoint"
        );
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<Ledger> {
    ensure!(bytes.len() <= MAX, "Story ledger exceeds 4 MiB");
    let ledger: Ledger = serde_json::from_slice(bytes)?;
    ledger.replay()?;
    Ok(ledger)
}
pub(crate) fn validate_bytes(bytes: &[u8]) -> Result<()> {
    decode(bytes).map(drop)
}
fn read(root: &Path) -> Result<Ledger> {
    let path = root.join(FILE);
    ensure_no_symlink_components(&path)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(
                meta.is_file() && meta.len() <= MAX as u64,
                "Invalid story ledger"
            );
            decode(&fs::read(path)?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ledger {
            schema: 1,
            events: vec![],
            arrivals: vec![],
        }),
        Err(e) => Err(e.into()),
    }
}

fn prior(items: &[Item], change: &Change) -> Option<usize> {
    items
        .iter()
        .filter(|x| {
            let old = &x.proposal.change;
            x.status == Status::Approved
                && !x.stale
                && old.property == change.property
                && old.audience == change.audience
                && old.day <= change.day
        })
        .max_by_key(|x| (x.proposal.change.day, x.id))
        .map(|x| x.id)
}

impl Ledger {
    fn replay(&self) -> Result<Vec<Item>> {
        ensure!(
            self.schema == 1 && self.events.len() <= 4096,
            "Unsupported story ledger"
        );
        self.validate_arrivals()?;
        let mut items: Vec<Item> = Vec::new();
        let mut positions = BTreeMap::new();
        for (idx, event) in self.events.iter().enumerate() {
            let id = idx + 1;
            ensure!(
                event.actor == "author" && event.time.len() <= 64,
                "Invalid author decision"
            );
            match &event.action {
                Action::Stage(proposal) => {
                    validate_proposal(proposal)?;
                    if let Some(previous) = proposal.previous {
                        ensure!(
                            positions.contains_key(&previous),
                            "Invalid memory dependency"
                        );
                    }
                    positions.insert(id, items.len());
                    items.push(Item {
                        id,
                        proposal: *proposal.clone(),
                        status: Status::Pending,
                        stale: false,
                        drift: Vec::new(),
                        changed: event.time.clone(),
                        decision: id,
                    });
                }
                Action::Decide { id: target, status } => {
                    let pos = *positions.get(target).context("Invalid decision target")?;
                    let item = &mut items[pos];
                    ensure!(
                        (item.status == Status::Pending) != (*status == Status::Pending),
                        "Undo the current decision before replacing it."
                    );
                    item.status = *status;
                    item.decision = id;
                    item.changed = event.time.clone();
                }
            }
        }
        Ok(items)
    }

    fn scoped(
        &self,
        root: &Path,
        book: &Book,
        audience: &Audience,
        count: usize,
        day: i32,
    ) -> Result<Vec<Item>> {
        let linked = self.events.iter().any(|e| match &e.action {
            Action::Stage(p) => {
                !p.pins.is_empty()
                    && &p.change.audience == audience
                    && p.reveal_position < count
                    && p.change.day <= day
            }
            _ => false,
        });
        let catalog = if linked {
            Catalog::load(root)?
        } else {
            Catalog::default()
        };
        self.materialize(root, book, Some((audience, count, day)), &catalog)
    }

    fn materialize(
        &self,
        root: &Path,
        book: &Book,
        scope: Option<(&Audience, usize, i32)>,
        catalog: &Catalog,
    ) -> Result<Vec<Item>> {
        let mut items = Vec::new();
        let mut revisions = BTreeMap::new();
        let mut current = |scene: &Scene, rev: &str, through: usize| {
            let saved = revisions.entry(scene.id.clone()).or_insert_with(|| {
                scene
                    .read(root)
                    .ok()
                    .map(|text| (digest(&text), text.chars().count()))
            });
            saved
                .as_ref()
                .is_some_and(|(hash, len)| hash == rev && *len >= through)
        };
        for mut item in self.replay()? {
            let p = &item.proposal;
            let c = &p.change;
            if let Some((audience, count, day)) = scope
                && (item.status != Status::Approved
                    || &c.audience != audience
                    || p.reveal_position >= count
                    || c.day > day)
            {
                continue;
            }
            let matches = |at: usize, id: &str, day: i32| {
                book.scenes.get(at).filter(|s| s.id == id && s.day == day)
            };
            if !catalog.current(&p.pins) {
                item.drift.push(Drift::Notebook);
            }
            if !matches(p.source_position, &c.scene, p.source_day)
                .is_some_and(|s| current(s, &c.revision, c.span[1]))
            {
                item.drift.push(Drift::Source);
            }
            if !matches(p.reveal_position, &c.reveal, p.reveal_day)
                .is_some_and(|s| current(s, &p.reveal_revision, 0))
                && !(c.reveal == c.scene && item.drift.contains(&Drift::Source))
            {
                item.drift.push(Drift::Reveal);
            }
            let now = prior(&items, c);
            if now != p.previous {
                item.drift.push(Drift::Predecessor {
                    expected: p.previous,
                    current: now,
                });
            }
            item.stale = !item.drift.is_empty();
            items.push(item);
        }
        Ok(items)
    }
}

/// The date governs validity. The visited prefix independently governs what
/// the audience has learned. Never let a hidden later change mask a known fact.
pub(crate) fn project(
    root: &Path,
    book: &Book,
    audience: &Audience,
    count: usize,
    day: i32,
) -> Result<Projection> {
    ensure!(count <= book.scenes.len(), "Invalid memory horizon");
    let ledger = read(root)?;
    let items = ledger.scoped(root, book, audience, count, day)?;
    let linked = items.iter().any(|item| !item.proposal.pins.is_empty());
    let mut sources = Vec::new();
    if linked {
        sources.push(evidence::NOTES.into());
    }
    for item in items.iter().filter(|x| !x.stale) {
        sources.push(book.scenes[item.proposal.source_position].path());
        sources.push(book.scenes[item.proposal.reveal_position].path());
    }
    let mut selected = BTreeMap::new();
    for item in &items {
        if item.stale {
            continue;
        }
        let c = &item.proposal.change;
        selected
            .entry(&c.property)
            .and_modify(|old: &mut &Item| {
                if (old.proposal.change.day, old.id) < (c.day, item.id) {
                    *old = item;
                }
            })
            .or_insert(item);
    }
    Ok(Projection {
        current: selected
            .values()
            .map(|x| DisclosedState {
                change: x.proposal.change.clone(),
            })
            .collect(),
        sources,
        head: digest(&serde_json::to_string(&ledger)?),
    })
}

/// A disclosed value and its scene citation. The evidence used for approval
/// remains accessible only through the separate author review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DisclosedState {
    pub change: Change,
}

pub(crate) struct Projection {
    pub current: Vec<DisclosedState>,
    pub sources: Vec<PathBuf>,
    pub head: String,
}

/// Author-side inspection requires an actual saved, linear manuscript.
pub fn state_at(
    root: &Path,
    book: &Book,
    audience: &Audience,
    count: usize,
    day: i32,
) -> Result<Vec<DisclosedState>> {
    crate::Reader::with_snapshot_lock(root, || {
        check_book(root, book)?;
        Ok(project(root, book, audience, count, day)?.current)
    })
}
