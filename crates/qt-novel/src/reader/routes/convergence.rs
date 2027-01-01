//! Author-only, local comparison of two actual arrivals. Keep counterfactual
//! evidence separate from route reports, review prompts and published data.
use super::*;
use crate::Viewpoint;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub enum RouteFinding {
    Discovery(String),
    Counter { id: String, value: u16 },
    Item { id: String, name: String },
    Relationship { pair: String, value: String },
    Knowledge { claim: String, scenes: Vec<String> },
}

#[derive(Debug)]
pub struct RelationshipConflict {
    pub pair: String,
    pub current: String,
    pub saved: String,
}

#[derive(Debug)]
pub struct Arrival {
    pub scene: String,
    pub via: Option<String>,
}

#[derive(Debug)]
pub struct RouteConvergence {
    titles: BTreeMap<String, String>,
    pub common: Vec<RouteFinding>,
    pub current_only: Vec<RouteFinding>,
    pub saved_only: Vec<RouteFinding>,
    pub conflicts: Vec<RelationshipConflict>,
    pub contract: Option<[Vec<ContractCheck>; 2]>,
    /// Explicit author inspection only, ordered current then saved.
    pub ledger: Option<[Vec<crate::story_ledger::RouteDecision>; 2]>,
    /// Branch-authored approvals are separate from pre-branch linear decisions.
    /// Present only for the explicit author memory comparison.
    pub branch_decisions: Option<[Vec<crate::story_ledger::ArrivalItem>; 2]>,
    pub current: Vec<Arrival>,
    pub saved: Vec<Arrival>,
}

fn arrivals(route: &ReadingRoute) -> Vec<Arrival> {
    std::iter::once(Arrival {
        scene: route.entry.clone(),
        via: None,
    })
    .chain(route.steps.iter().map(|s| Arrival {
        scene: s.to.clone(),
        via: Some(s.label.clone()),
    }))
    .collect()
}

// Charge repeated visits before applying any effects. Even an idempotent
// grant or a blocked choice can make a loop expensive to replay.
pub(in crate::reader) fn check_work(
    graph: &StoryStructure,
    paths: [&ReadingRoute; 2],
) -> Result<()> {
    let mut work = 0usize;
    let mut bytes = 0usize;
    for path in paths {
        for (index, id) in path.visited().enumerate() {
            work += graph.discoveries.get(id).map_or(0, BTreeSet::len);
            bytes += id.len();
            if let Some(step) = path.steps.get(index) {
                ensure!(
                    step.label.len() <= 4096,
                    "Comparison incomplete. Choice label exceeds 4 KiB."
                );
                bytes += step.label.len();
                for choice in graph.choices.get(id).into_iter().flatten() {
                    work += 1;
                    if choice.label == step.label {
                        let rules = &choice.rules;
                        work += choice.requires.len()
                            + rules.forbids.len()
                            + rules.requires_relationships.len()
                            + rules.remove.len()
                            + rules.grant.len()
                            + rules.relationships.len();
                        break;
                    }
                }
            }
            ensure!(
                work <= 100_000 && bytes <= 2 * 1024 * 1024,
                "Comparison incomplete. Too many route rules or visits."
            );
        }
    }
    Ok(())
}

impl Reader {
    /// Compare the open preview with a named checkpoint without moving either
    /// route. Both paths and both viewpoint projections use one saved snapshot.
    pub fn convergence(
        &self,
        root: &Path,
        current: &ReadingRoute,
        name: &str,
        who: &Viewpoint,
    ) -> Result<RouteConvergence> {
        self.compare_arrivals(root, current, name, who, false)
    }

    /// Include approved Reader decisions from before this manuscript branched.
    /// Never use these counterfactuals in prompts or reader publications.
    pub fn convergence_with_ledger(
        &self,
        root: &Path,
        current: &ReadingRoute,
        name: &str,
    ) -> Result<RouteConvergence> {
        self.compare_arrivals(root, current, name, &Viewpoint::Reader, true)
    }

    fn compare_arrivals(
        &self,
        root: &Path,
        current: &ReadingRoute,
        name: &str,
        who: &Viewpoint,
        ledger: bool,
    ) -> Result<RouteConvergence> {
        Self::with_snapshot_lock(root, || {
            let saved = ReadingRoute::load_checkpoint(root, name)?;
            ensure!(
                current.branching && saved.branching,
                "Compare paths in a branching manuscript."
            );
            ensure!(
                current.current() == saved.current(),
                "Choose a checkpoint at {}. This one ends at {}.",
                current.current(),
                saved.current()
            );
            ensure!(
                current.len_steps() < 4096 && saved.len_steps() < 4096,
                "Comparison is limited to 4,096 visits per path."
            );
            let fresh = Self::read_snapshot(root)?;
            check_work(
                fresh
                    .structure
                    .as_ref()
                    .context("The manuscript is now linear. Restart preview.")?,
                [current, &saved],
            )?;
            let a = current.replay(&fresh)?;
            let b = saved.replay(&fresh)?;
            ensure!(
                a.flags.len()
                    + b.flags.len()
                    + a.links.len()
                    + b.links.len()
                    + a.counters.len()
                    + b.counters.len()
                    <= 4096,
                "Comparison incomplete. More than 4,096 state entries."
            );
            ensure!(
                current.steps != saved.steps,
                "These paths are identical. Choose a different route."
            );
            let visited: BTreeSet<_> = current.visited().chain(saved.visited()).collect();
            ensure!(
                self.book == fresh.book
                    && self.structure == fresh.structure
                    && visited
                        .iter()
                        .all(|id| self.prose.get(*id) == fresh.prose.get(*id)),
                "The manuscript changed. Restart preview before comparing."
            );
            let mut titles = BTreeMap::new();
            let mut title_budget = 1024 * 1024usize;
            for (id, title) in fresh.scene_titles().filter(|(id, _)| visited.contains(id)) {
                ensure!(
                    title.len() <= 1024 && title.len() <= title_budget,
                    "Comparison incomplete. Scene titles are too long."
                );
                title_budget -= title.len();
                titles.insert(id.to_owned(), title.to_owned());
            }
            let mut result = RouteConvergence {
                titles,
                common: Vec::new(),
                current_only: Vec::new(),
                saved_only: Vec::new(),
                conflicts: Vec::new(),
                contract: {
                    let contracts = crate::reader::contracts::all(root)?;
                    if let Some(c) = contracts.get(current.current()) {
                        Some([
                            c.checks(&fresh, current, &contracts)?,
                            c.checks(&fresh, &saved, &contracts)?,
                        ])
                    } else {
                        None
                    }
                },
                ledger: ledger
                    .then(|| {
                        crate::story_ledger::route_decisions(
                            root,
                            &fresh.book,
                            &fresh,
                            [current, &saved],
                        )
                    })
                    .transpose()?,
                branch_decisions: ledger
                    .then(|| {
                        Ok::<_, anyhow::Error>([
                            crate::story_ledger::arrival_values(root, &fresh, current)?,
                            crate::story_ledger::arrival_values(root, &fresh, &saved)?,
                        ])
                    })
                    .transpose()?,
                current: arrivals(current),
                saved: arrivals(&saved),
            };
            for flag in a.flags.union(&b.flags) {
                let finding = fresh
                    .structure
                    .as_ref()
                    .and_then(|graph| graph.inventory_items.get(*flag))
                    .map_or_else(
                        || RouteFinding::Discovery((*flag).to_owned()),
                        |name| RouteFinding::Item {
                            id: (*flag).to_owned(),
                            name: name.clone(),
                        },
                    );
                result
                    .group(a.flags.contains(flag), b.flags.contains(flag))
                    .push(finding);
            }
            for &id in a
                .counters
                .keys()
                .chain(b.counters.keys())
                .collect::<BTreeSet<_>>()
            {
                let value = |n| RouteFinding::Counter {
                    id: id.to_owned(),
                    value: n,
                };
                let current = a.counters.get(id).copied().unwrap_or_default();
                let saved = b.counters.get(id).copied().unwrap_or_default();
                if current == saved {
                    result.common.push(value(current));
                } else {
                    result.current_only.push(value(current));
                    result.saved_only.push(value(saved));
                }
            }
            for pair in a
                .links
                .keys()
                .chain(b.links.keys())
                .copied()
                .collect::<BTreeSet<_>>()
            {
                let (left, right) = (a.links.get(pair), b.links.get(pair));
                if let (Some(x), Some(y)) = (left, right)
                    && x != y
                {
                    result.conflicts.push(RelationshipConflict {
                        pair: pair.to_owned(),
                        current: (*x).to_owned(),
                        saved: (*y).to_owned(),
                    });
                } else if let Some(value) = left.or(right) {
                    result.group(left.is_some(), right.is_some()).push(
                        RouteFinding::Relationship {
                            pair: pair.to_owned(),
                            value: (*value).to_owned(),
                        },
                    );
                }
            }
            let [left, mut right] =
                crate::story::paired_facts(root, &fresh, [current, &saved], who)?;
            let mut remaining = 2 * 1024 * 1024usize;
            for (claim, scenes) in left.values().chain(right.values()) {
                ensure!(
                    claim.len() <= 8192 && scenes.len() <= 32,
                    "Comparison incomplete. A notebook entry exceeds 8 KiB or 32 citations."
                );
                remaining = remaining
                    .checked_sub(claim.len() + scenes.iter().map(String::len).sum::<usize>())
                    .context("Comparison incomplete. Disclosed evidence exceeds 2 MiB.")?;
            }
            for (id, (claim, scenes)) in left {
                result
                    .group(true, right.remove(&id).is_some())
                    .push(RouteFinding::Knowledge { claim, scenes });
            }
            for (claim, scenes) in right.into_values() {
                result
                    .saved_only
                    .push(RouteFinding::Knowledge { claim, scenes });
            }
            Ok(result)
        })
    }
}

impl RouteConvergence {
    pub fn title<'a>(&'a self, scene: &'a str) -> &'a str {
        self.titles.get(scene).map_or(scene, String::as_str)
    }

    // Called only for members of the union of both projections.
    fn group(&mut self, current: bool, saved: bool) -> &mut Vec<RouteFinding> {
        if current && saved {
            &mut self.common
        } else if current {
            &mut self.current_only
        } else {
            &mut self.saved_only
        }
    }
}
