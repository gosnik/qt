//! Conservative projection of previously approved linear reader decisions onto
//! two concrete branch paths. This module never stages or changes decisions.
use super::*;
use crate::{Reader, ReadingRoute};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteDecision {
    pub reference: DecisionRef,
    pub property: String,
    pub value: String,
    pub day: i32,
    /// First matching rendered source and disclosure visits, numbered from one.
    pub source_visit: usize,
    pub reveal_visit: usize,
}

// Bound the work before replay. A visit can inspect every choice at a scene,
// including locked choices and large rule sets, even when it follows one link.
fn check_work(graph: &StoryStructure, routes: [&ReadingRoute; 2]) -> Result<()> {
    let mut work = 100_000usize;
    let mut bytes = 2 * 1024 * 1024usize;
    for route in routes {
        ensure!(
            route.is_branching() && route.len_steps() < 4096,
            "Use branching paths of at most 4,096 visits."
        );
        for scene in route.visited() {
            let discoveries = graph.discoveries.get(scene).map_or(0, BTreeSet::len);
            work = work
                .checked_sub(1 + discoveries)
                .context("Route memory comparison exceeds the work limit.")?;
            bytes = bytes
                .checked_sub(scene.len())
                .context("Route memory comparison exceeds the size limit.")?;
            for choice in graph.choices.get(scene).into_iter().flatten() {
                let rules = &choice.rules;
                let cost = 1
                    + choice.requires.len()
                    + rules.forbids.len()
                    + rules.grant.len()
                    + rules.remove.len()
                    + rules.requires_relationships.len()
                    + rules.relationships.len();
                work = work
                    .checked_sub(cost)
                    .context("Route memory comparison exceeds the work limit.")?;
                bytes = bytes
                    .checked_sub(choice.label.len() + choice.to.len())
                    .context("Route memory comparison exceeds the size limit.")?;
            }
        }
    }
    Ok(())
}

type VisitIndex = BTreeMap<(String, String), Vec<usize>>;

fn visits(route: &ReadingRoute, reader: &Reader) -> Result<VisitIndex> {
    let rendered = route.rendered(reader)?;
    let mut hashes = HashMap::new();
    let mut remaining = 16 * 1024 * 1024usize;
    let mut index = BTreeMap::new();
    for (i, (scene, text)) in route.visited().zip(rendered).enumerate() {
        // Rendered slices borrow this immutable Reader, so repeated visits
        // to one rendering can reuse its hash without re-reading long prose.
        let key = (text.as_ptr(), text.len());
        let revision = match hashes.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                remaining = remaining
                    .checked_sub(text.len())
                    .context("Route memory comparison exceeds the prose limit.")?;
                entry.insert(digest(text))
            }
        };
        index
            .entry((scene.to_owned(), revision.clone()))
            .or_insert_with(Vec::new)
            .push(i + 1);
    }
    Ok(index)
}

fn project_route(
    index: &VisitIndex,
    items: &[Item],
    references: &BTreeMap<usize, DecisionRef>,
    day: i32,
) -> Vec<RouteDecision> {
    let mut eligible = BTreeMap::<usize, usize>::new();
    let mut selected = BTreeMap::<String, RouteDecision>::new();
    for item in items {
        let p = &item.proposal;
        let c = &p.change;
        if item.status != Status::Approved
            || item.stale
            || c.audience != Audience::Reader
            || c.day > day
        {
            continue;
        }
        let Some(source_visit) = index
            .get(&(c.scene.clone(), c.revision.clone()))
            .and_then(|v| v.first())
            .copied()
        else {
            continue;
        };
        let Some(reveal_visits) = index.get(&(c.reveal.clone(), p.reveal_revision.clone())) else {
            continue;
        };
        // A decision derived from an off-path, stale, or unrevealed predecessor
        // cannot become known simply because its own source was visited.
        let earliest_reveal = match p.previous {
            Some(previous) => match eligible.get(&previous) {
                Some(parent_reveal) => source_visit.max(*parent_reveal),
                None => continue,
            },
            None => source_visit,
        };
        // The actual reveal must occur after the predecessor is disclosed.
        // Taking max() of two visit numbers would invent a reveal at a scene
        // that the reader may never have revisited.
        let Some(&reveal_visit) =
            reveal_visits.get(reveal_visits.partition_point(|v| *v < earliest_reveal))
        else {
            continue;
        };
        let Some(reference) = references.get(&item.id) else {
            continue;
        };
        eligible.insert(item.id, reveal_visit);
        let decision = RouteDecision {
            reference: reference.clone(),
            property: c.property.clone(),
            value: c.value.clone(),
            day: c.day,
            source_visit,
            reveal_visit,
        };
        selected
            .entry(c.property.clone())
            .and_modify(|old| {
                if (old.day, old.reference.id) < (decision.day, decision.reference.id) {
                    *old = decision.clone();
                }
            })
            .or_insert(decision);
    }
    selected.into_values().collect()
}

/// Compare approved linear reader decisions along two validated branch paths.
/// The caller holds the manuscript snapshot lock. No lock or write occurs here.
pub(crate) fn route_decisions(
    root: &Path,
    book: &Book,
    reader: &Reader,
    routes: [&ReadingRoute; 2],
) -> Result<[Vec<RouteDecision>; 2]> {
    ensure!(
        Book::pending_restore(root)?.is_none()
            && Book::load(root)? == *book
            && reader.manuscript().0 == book,
        "Reload the manuscript before comparing memory."
    );
    ensure!(
        routes[0].current() == routes[1].current(),
        "Compare paths ending at the same scene."
    );
    let graph = reader
        .structure
        .as_ref()
        .context("Choose a branching manuscript.")?;
    ensure!(
        StoryStructure::load(root)?.as_ref() == Some(graph),
        "Story graph changed. Reload Reader before comparing memory."
    );
    check_work(graph, routes)?;
    let day = book
        .scenes
        .iter()
        .find(|s| s.id == routes[0].current())
        .context("Missing comparison scene.")?
        .day;
    // Replay every path before reading the ledger, and bind evidence to the
    // actual rendered text, including conditional passages.
    let indices = [visits(routes[0], reader)?, visits(routes[1], reader)?];
    let ledger = read(root)?;
    let items = ledger.scoped(root, book, &Audience::Reader, book.scenes.len(), i32::MAX)?;
    let decisions = Decisions::from_items(&ledger, book, &items)?;
    let references = decisions
        .choices()
        .map(|d| (d.reference.id, d.reference.clone()))
        .collect();
    Ok(indices.map(|index| project_route(&index, &items, &references, day)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: usize, scene: &str, reveal: &str, previous: Option<usize>) -> Item {
        Item {
            id,
            proposal: Proposal {
                change: Change {
                    property: "door".into(),
                    value: format!("value {id}"),
                    day: id as i32,
                    audience: Audience::Reader,
                    scene: scene.into(),
                    span: [0, 1],
                    revision: format!("{scene}-revision"),
                    reveal: reveal.into(),
                },
                previous,
                source_position: 0,
                source_day: 0,
                reveal_position: 0,
                reveal_day: 0,
                reveal_revision: format!("{reveal}-revision"),
                pins: vec![],
                baseline: None,
            },
            status: Status::Approved,
            stale: false,
            drift: vec![],
            changed: String::new(),
            decision: id,
        }
    }

    #[test]
    fn dependent_reveal_requires_a_real_visit_after_its_predecessor() {
        let items = [item(1, "A", "B", None), item(2, "C", "C", Some(1))];
        let refs = (1..=2)
            .map(|id| {
                (
                    id,
                    DecisionRef {
                        id,
                        revision: format!("revision {id}"),
                    },
                )
            })
            .collect();
        let mut index = VisitIndex::from([
            (("A".into(), "A-revision".into()), vec![1]),
            (("C".into(), "C-revision".into()), vec![2]),
            (("B".into(), "B-revision".into()), vec![3]),
        ]);
        let early = project_route(&index, &items, &refs, 10);
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].reference.id, 1);
        index
            .get_mut(&("C".into(), "C-revision".into()))
            .unwrap()
            .push(4);
        let revisited = project_route(&index, &items, &refs, 10);
        assert_eq!(revisited.len(), 1);
        assert_eq!(revisited[0].reference.id, 2);
        assert_eq!(revisited[0].source_visit, 2);
        assert_eq!(revisited[0].reveal_visit, 4);
    }
}
