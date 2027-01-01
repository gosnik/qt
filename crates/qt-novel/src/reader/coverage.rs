//! Compare observed playthroughs with the reachability of the saved graph.
//! All navigation evidence stays in the local author report.
use super::*;
use crate::structure::PathNode;
use std::collections::BTreeSet;

mod audit;
pub use audit::{ArrivalAudit, ArrivalFinding};

pub struct PlayReport {
    pub runs: [Playtest; 3],
    pub coverage: PlayCoverage,
    pub audit: ArrivalAudit,
}

#[derive(Default)]
pub struct CoverageCount {
    pub hit: usize,
    pub total: usize,
}

#[derive(Default)]
pub struct PlayCoverage {
    pub scenes: CoverageCount,
    pub choices: CoverageCount,
    pub endings: CoverageCount,
    pub incomplete: Option<String>,
    pub gaps: Vec<CoverageGap>,
    pub omitted: usize,
}

pub struct CoverageGap {
    pub scene: String,
    pub title: Option<String>,
    pub choice: Option<usize>,
    pub label: Option<String>,
    pub ending: bool,
    pub reachable: Option<bool>,
    pub witness: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Target<'a> {
    Scene(&'a str),
    Choice(&'a str, usize),
    Ending(&'a str),
}

impl Reader {
    pub fn play_report(&self, root: &Path, limit: usize) -> Result<PlayReport> {
        let contracts = self.playtest_contracts(root, limit)?;
        let runs = [PlayPolicy::First, PlayPolicy::Last, PlayPolicy::Explore]
            .map(|policy| self.walk_policy(policy, limit, &contracts));
        let linear;
        let graph = if let Some(graph) = &self.structure {
            graph
        } else {
            linear = StoryStructure {
                entry: self.entry().map(str::to_owned),
                choices: self
                    .book
                    .scenes
                    .windows(2)
                    .map(|pair| (pair[0].id.clone(), vec![Self::continue_to(&pair[1].id)]))
                    .collect(),
                endings: self
                    .book
                    .scenes
                    .last()
                    .map(|s| s.id.clone())
                    .into_iter()
                    .collect(),
                ..Default::default()
            };
            &linear
        };
        let ids = self
            .book
            .scenes
            .iter()
            .map(|s| s.id.clone())
            .collect::<BTreeSet<_>>();
        let paths = if !self.stale_variants.is_empty() {
            Err(anyhow::anyhow!("Review stale conditional prose first."))
        } else if graph.choices.iter().any(|(from, choices)| {
            !ids.contains(from) || choices.iter().any(|c| !ids.contains(&c.to))
        }) || !graph.endings.is_subset(&ids)
        {
            Err(anyhow::anyhow!("Repair missing scene references first."))
        } else {
            graph.paths(&ids, &BTreeSet::new())
        };
        let mut coverage = PlayCoverage::default();
        let nodes = paths.unwrap_or_else(|e| {
            coverage.incomplete = Some(e.to_string());
            Vec::new()
        });
        let mut reachable = BTreeMap::new();
        for (index, node) in nodes.iter().enumerate() {
            reachable.entry(Target::Scene(node.scene)).or_insert(index);
            if node.exits.is_empty() && graph.endings.contains(node.scene) {
                reachable.entry(Target::Ending(node.scene)).or_insert(index);
            }
            for &(slot, _) in &node.exits {
                reachable
                    .entry(Target::Choice(node.scene, slot))
                    .or_insert(index);
            }
        }
        let mut observed = BTreeSet::new();
        for run in &runs {
            for visit in &run.visits {
                observed.insert(Target::Scene(&visit.scene));
                if let Some(slot) = visit.chosen_slot {
                    observed.insert(Target::Choice(&visit.scene, slot));
                }
            }
            if run.stop == PlayStop::Ending
                && let Some(last) = run.visits.last()
            {
                observed.insert(Target::Ending(&last.scene));
            }
        }

        let titles = self.scene_titles().collect::<BTreeMap<_, _>>();
        let mut bytes = 1024 * 1024usize;
        let mut witness_bytes = 1024 * 1024usize;
        let mut record = |target| {
            let (count, scene, choice, ending) = match target {
                Target::Scene(id) => (&mut coverage.scenes, id, None, false),
                Target::Choice(id, slot) => (&mut coverage.choices, id, Some(slot), false),
                Target::Ending(id) => (&mut coverage.endings, id, None, true),
            };
            count.total += 1;
            if observed.contains(&target) {
                count.hit += 1;
                return;
            }
            let label = choice.map(|slot| graph.choices[scene][slot].label.as_str());
            let title = titles.get(scene).copied();
            let Some(rest) = bytes.checked_sub(
                128 + scene.len() + title.map_or(0, str::len) + label.map_or(0, str::len),
            ) else {
                coverage.omitted += 1;
                return;
            };
            bytes = rest;
            let index = reachable.get(&target);
            let allowance = witness_bytes.min(4096);
            let mut remaining = allowance;
            let witness = index.and_then(|&at| {
                let path = PathNode::coverage_path(&nodes, at, &mut remaining)?;
                if let (Some(slot), Some(label)) = (choice, label) {
                    remaining = remaining.checked_sub(32 + label.len())?;
                    Some(format!("{path} → #{} {label}", slot + 1))
                } else {
                    Some(path)
                }
            });
            if witness.is_some() {
                witness_bytes -= allowance - remaining;
            }
            coverage.gaps.push(CoverageGap {
                title: title.map(str::to_owned),
                scene: scene.to_owned(),
                choice,
                ending,
                label: label.map(str::to_owned),
                reachable: coverage.incomplete.is_none().then_some(index.is_some()),
                witness,
            });
        };
        for scene in &self.book.scenes {
            record(Target::Scene(&scene.id));
        }
        for ending in &graph.endings {
            record(Target::Ending(ending));
        }
        for (from, choices) in &graph.choices {
            for slot in 0..choices.len() {
                record(Target::Choice(from, slot));
            }
        }
        let audit = if let Some(reason) = &coverage.incomplete {
            ArrivalAudit {
                incomplete: Some(reason.clone()),
                ..Default::default()
            }
        } else {
            audit::build(self, graph, &ids, &nodes, &contracts)
        };
        Ok(PlayReport {
            runs,
            coverage,
            audit,
        })
    }
}
