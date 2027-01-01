//! Private Reader property changes anchored to an actual branching arrival.
//! Linear ledger IDs and replay are independent of this event stream.
use super::{Ledger, Status, read};
use crate::{Reader, ReadingRoute, reader::threads::Anchor, structure::validate_identifier};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    at: Anchor,
    day: i32,
    property: String,
    value: String,
    quote: String,
    previous: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Action {
    Stage(Proposal),
    Decide { id: usize, status: Status },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    actor: String,
    time: String,
    action: Action,
}

/// An author-only arrival proposal and its current path-specific status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrivalItem {
    pub id: usize,
    pub previous: Option<usize>,
    pub visit: usize,
    pub day: i32,
    pub property: String,
    pub value: String,
    pub quote: String,
    pub status: Status,
    pub stale: bool,
    pub current: bool,
}

#[derive(Clone, Debug)]
pub struct ArrivalReview {
    root: PathBuf,
    reader: Reader,
    route: ReadingRoute,
    ledger: Ledger,
    items: Vec<ArrivalItem>,
    prose: String,
}

fn bounded_text(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text == text.trim()
        && text.len() <= max
        && !text.chars().any(char::is_control)
}

fn hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn unique(text: &str, quote: &str) -> bool {
    if quote.trim().is_empty() || quote.len() > 1024 {
        return false;
    }
    let Some(start) = text.find(quote) else {
        return false;
    };
    let Some(first) = text[start..].chars().next() else {
        return false;
    };
    !text[start + first.len_utf8()..].contains(quote)
}

impl Ledger {
    pub(super) fn validate_arrivals(&self) -> Result<()> {
        ensure!(self.arrivals.len() <= 4096, "Too many arrival events.");
        let mut stages: BTreeMap<usize, (&Proposal, Status)> = BTreeMap::new();
        for (index, event) in self.arrivals.iter().enumerate() {
            let id = index + 1;
            ensure!(
                event.actor == "author" && event.time.len() <= 64,
                "Invalid arrival event."
            );
            match &event.action {
                Action::Stage(p) => {
                    validate_identifier(&p.at.scene, "arrival scene")?;
                    ensure!(
                        (1..=4096).contains(&p.at.visit)
                            && hash(&p.at.path)
                            && hash(&p.at.source)
                            && bounded_text(&p.property, 128)
                            && bounded_text(&p.value, 4096)
                            && !p.quote.trim().is_empty()
                            && p.quote.len() <= 1024
                            && !p.quote.contains('\0'),
                        "Invalid arrival proposal."
                    );
                    if let Some(previous) = p.previous {
                        let (parent, status) = stages
                            .get(&previous)
                            .context("Invalid arrival predecessor.")?;
                        ensure!(
                            parent.property == p.property && *status == Status::Approved,
                            "Invalid arrival property dependency."
                        );
                    }
                    stages.insert(id, (p, Status::Pending));
                }
                Action::Decide { id, status } => {
                    let (_, previous) = stages
                        .get_mut(id)
                        .context("Invalid arrival decision target.")?;
                    ensure!(
                        matches!(
                            (*previous, *status),
                            (Status::Pending, Status::Approved | Status::Dismissed)
                                | (Status::Approved, Status::Dismissed)
                        ),
                        "Invalid arrival decision."
                    );
                    *previous = *status;
                }
            }
        }
        Ok(())
    }
}

struct PathEvidence<'a> {
    anchors: Vec<Anchor>,
    rendered: Vec<&'a str>,
    days: BTreeMap<&'a str, i32>,
}

impl<'a> PathEvidence<'a> {
    fn new(reader: &'a Reader, route: &'a ReadingRoute) -> Result<Self> {
        ensure!(
            route.is_branching() && route.len_steps() < 4096,
            "Use a branching path of at most 4,096 visits."
        );
        let graph = reader
            .structure
            .as_ref()
            .context("Choose a branching manuscript.")?;
        let mut work = 100_000usize;
        let mut bytes = 2 * 1024 * 1024usize;
        for scene in route.visited() {
            work = work
                .checked_sub(1 + graph.discoveries.get(scene).map_or(0, BTreeSet::len))
                .context("Arrival review exceeds the route work limit.")?;
            for c in graph.choices.get(scene).into_iter().flatten() {
                let r = &c.rules;
                work = work
                    .checked_sub(
                        1 + c.requires.len()
                            + r.forbids.len()
                            + r.grant.len()
                            + r.remove.len()
                            + r.requires_relationships.len()
                            + r.relationships.len(),
                    )
                    .context("Arrival review exceeds the route work limit.")?;
                bytes = bytes
                    .checked_sub(c.label.len() + c.to.len())
                    .context("Arrival review exceeds the route size limit.")?;
            }
        }
        let rendered = route.rendered(reader)?;
        let mut seen = BTreeSet::new();
        let mut remaining = 16 * 1024 * 1024usize;
        for text in &rendered {
            if seen.insert((text.as_ptr(), text.len())) {
                remaining = remaining
                    .checked_sub(text.len())
                    .context("Arrival prose exceeds the size limit.")?;
            }
        }
        let anchors = route.thread_anchors(reader)?;
        ensure!(anchors.len() == rendered.len(), "Incomplete arrival path.");
        let days = reader
            .manuscript()
            .0
            .scenes
            .iter()
            .map(|s| (s.id.as_str(), s.day))
            .collect();
        Ok(Self {
            anchors,
            rendered,
            days,
        })
    }

    fn day(&self, scene: &str) -> Result<i32> {
        self.days
            .get(scene)
            .copied()
            .context("Missing arrival scene.")
    }
}

fn materialize(ledger: &Ledger, path: &PathEvidence<'_>) -> Result<Vec<ArrivalItem>> {
    ledger.validate_arrivals()?;
    let end = path.anchors.last().context("Missing arrival.")?;
    let day = path.day(&end.scene)?;
    let positions = path
        .anchors
        .iter()
        .enumerate()
        .map(|(i, a)| (a.path.as_str(), i))
        .collect::<BTreeMap<_, _>>();
    let mut stages = BTreeMap::new();
    for (i, event) in ledger.arrivals.iter().enumerate() {
        match &event.action {
            Action::Stage(p) => {
                stages.insert(i + 1, (p, Status::Pending));
            }
            Action::Decide { id, status } => {
                stages.get_mut(id).context("Invalid arrival decision.")?.1 = *status;
            }
        }
    }
    // Evaluate in visit order, using event order for changes at the same visit.
    let mut on_path = stages
        .into_iter()
        .filter_map(|(id, (p, status))| {
            positions
                .get(p.at.path.as_str())
                .map(|&i| (i, id, p, status))
        })
        .collect::<Vec<_>>();
    on_path.sort_by_key(|(visit, id, _, _)| (*visit, *id));
    let mut items: Vec<ArrivalItem> = Vec::new();
    let mut properties: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut work = 2_000_000usize;
    let mut quote_bytes = 16 * 1024 * 1024usize;
    for (i, id, p, status) in on_path {
        let anchor = &path.anchors[i];
        let text = path.rendered[i];
        let matching_anchor =
            p.at == *anchor && path.day(&anchor.scene)? == p.day && text.len() <= 128 * 1024;
        if matching_anchor {
            quote_bytes = quote_bytes
                .checked_sub(text.len())
                .context("Arrival quote search exceeds the size limit.")?;
        }
        let evidence_ok = matching_anchor && unique(text, &p.quote);
        let candidates = properties.entry(p.property.clone()).or_default();
        work = work
            .checked_sub(candidates.len() + 1)
            .context("Arrival history exceeds the work limit.")?;
        let previous = candidates
            .iter()
            .map(|&n| &items[n])
            .filter(|item| item.status == Status::Approved && !item.stale && item.day <= p.day)
            .max_by_key(|item| (item.day, item.visit, item.id))
            .map(|item| item.id);
        let stale = !evidence_ok || previous != p.previous;
        candidates.push(items.len());
        items.push(ArrivalItem {
            id,
            previous: p.previous,
            visit: i + 1,
            day: p.day,
            property: p.property.clone(),
            value: p.value.clone(),
            quote: p.quote.clone(),
            status,
            stale,
            current: false,
        });
    }
    for candidates in properties.values() {
        if let Some(index) = candidates
            .iter()
            .copied()
            .filter(|&n| {
                items[n].status == Status::Approved && !items[n].stale && items[n].day <= day
            })
            .max_by_key(|&n| (items[n].day, items[n].visit, items[n].id))
        {
            items[index].current = true;
        }
    }
    items.sort_by_key(|item| item.id);
    Ok(items)
}

fn load_inner(root: &Path, reader: &Reader, route: &ReadingRoute) -> Result<ArrivalReview> {
    let fresh = Reader::read_snapshot(root)?;
    ensure!(
        fresh.manuscript() == reader.manuscript() && fresh.structure == reader.structure,
        "Manuscript changed. Restart the arrival review."
    );
    let path = PathEvidence::new(&fresh, route)?;
    let ledger = read(root)?;
    let items = materialize(&ledger, &path)?;
    let prose = path.rendered.last().context("Missing arrival prose.")?;
    ensure!(prose.len() <= 128 * 1024, "Arrival prose exceeds 128 KiB.");
    let prose = (*prose).to_owned();
    Ok(ArrivalReview {
        root: root.into(),
        reader: fresh,
        route: route.clone(),
        ledger,
        items,
        prose,
    })
}

impl ArrivalReview {
    pub fn load(root: &Path, reader: &Reader, route: &ReadingRoute) -> Result<Self> {
        Reader::with_snapshot_lock(root, || load_inner(root, reader, route))
    }
    pub fn prose(&self) -> &str {
        &self.prose
    }
    pub fn items(&self) -> &[ArrivalItem] {
        &self.items
    }

    fn edit(&self, root: &Path, action: impl FnOnce(&Self) -> Result<Action>) -> Result<Self> {
        ensure!(
            self.root == root,
            "Arrival review belongs to another project."
        );
        crate::with_book_lock(root, |root| {
            let fresh = load_inner(root, &self.reader, &self.route)?;
            ensure!(
                fresh.ledger == self.ledger && fresh.items == self.items,
                "Arrival memory changed. Reload before reviewing."
            );
            let action = action(&fresh)?;
            let mut ledger = fresh.ledger;
            ledger.arrivals.push(Event {
                actor: "author".into(),
                time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                action,
            });
            let bytes = serde_json::to_vec_pretty(&ledger)?;
            super::validate_bytes(&bytes)?;
            let path = PathEvidence::new(&fresh.reader, &fresh.route)?;
            materialize(&ledger, &path)?;
            super::atomic_write(&root.join(super::FILE), &bytes)?;
            load_inner(root, &self.reader, &self.route)
        })
    }

    pub fn stage(&self, root: &Path, property: &str, value: &str, quote: &str) -> Result<Self> {
        self.edit(root, |fresh| {
            let property = property.trim();
            let value = value.trim();
            ensure!(
                bounded_text(property, 128) && bounded_text(value, 4096),
                "Enter a bounded property and value."
            );
            ensure!(
                unique(&fresh.prose, quote),
                "Quote must occur exactly once in the current rendered passage."
            );
            let path = PathEvidence::new(&fresh.reader, &fresh.route)?;
            let at = path.anchors.last().context("Missing arrival.")?.clone();
            let day = path.day(&at.scene)?;
            ensure!(
                !fresh.items.iter().any(|item| item.visit == at.visit
                    && item.property == property
                    && item.value == value
                    && item.quote == quote
                    && !item.stale
                    && item.status != Status::Dismissed),
                "This arrival proposal is already in review history."
            );
            let previous = fresh
                .items
                .iter()
                .filter(|item| {
                    item.property == property
                        && item.status == Status::Approved
                        && !item.stale
                        && item.day <= day
                })
                .max_by_key(|item| (item.day, item.visit, item.id))
                .map(|item| item.id);
            Ok(Action::Stage(Proposal {
                at,
                day,
                property: property.into(),
                value: value.into(),
                quote: quote.into(),
                previous,
            }))
        })
    }

    /// Dismissal also withdraws an approved change. Dependents then become stale.
    pub fn decide(&self, root: &Path, id: usize, status: Status) -> Result<Self> {
        self.edit(root, |fresh| {
            let item = fresh
                .items
                .iter()
                .find(|item| item.id == id)
                .context("Proposal is not on this path.")?;
            ensure!(
                matches!(
                    (item.status, status),
                    (Status::Pending, Status::Approved | Status::Dismissed)
                        | (Status::Approved, Status::Dismissed)
                ),
                "This arrival decision is no longer available."
            );
            ensure!(
                status != Status::Approved || !item.stale,
                "Arrival evidence or predecessor changed. Stage a fresh proposal."
            );
            Ok(Action::Decide { id, status })
        })
    }
}

/// Current approved Reader values only. Caller holds the shared manuscript lock.
pub(crate) fn arrival_values(
    root: &Path,
    reader: &Reader,
    route: &ReadingRoute,
) -> Result<Vec<ArrivalItem>> {
    Ok(load_inner(root, reader, route)?
        .items
        .into_iter()
        .filter(|item| item.current)
        .collect())
}
