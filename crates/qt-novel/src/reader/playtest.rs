//! Reproducible, read-only walks of the saved reader snapshot. The policies
//! see only available choices. The host detects repeated navigation states.
use super::*;
use crate::{RouteEffect, StoryStructure, structure::RouteState};
use std::collections::BTreeSet;

mod motifs;
pub use motifs::{MotifHit, MotifMatches};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayPolicy {
    First,
    Last,
    /// Prefer the first destination not seen on this walk, then the first choice.
    Explore,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PlayStop {
    Ending,
    DeadEnd,
    Blocked,
    MissingScene(String),
    StalePassage(String),
    /// The repeated visit is retained. Visit numbers start at one.
    Loop {
        first_visit: usize,
    },
    VisitLimit,
    WorkLimit,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PlayVisit {
    pub scene: String,
    pub title: String,
    pub markdown: String,
    pub day: i32,
    /// Earlier visit with identical nonblank rendered prose, even across scenes.
    pub repeated_from: Option<usize>,
    pub offered: Vec<String>,
    pub destinations: Vec<String>,
    pub blocked: usize,
    /// Reader-facing inventory changes on arrival at this visit.
    pub items_gained: Vec<String>,
    pub items_lost: Vec<String>,
    pub contract: Option<ContractCheck>,
    /// Index in the offered list. The final visit has no choice unless the
    /// destination is missing or could not be inspected.
    pub chosen: Option<usize>,
    pub(super) chosen_slot: Option<usize>,
}

fn record_items<'a>(
    graph: &'a StoryStructure,
    effect: RouteEffect<'a>,
    gained: &mut Vec<&'a str>,
    lost: &mut Vec<&'a str>,
) {
    let (id, target) = match effect {
        RouteEffect::Discovered(id) | RouteEffect::Granted(id) => (id, gained),
        RouteEffect::Removed(id) => (id, lost),
        RouteEffect::Relationship { .. } | RouteEffect::Counter { .. } => return,
    };
    if let Some(name) = graph.inventory_items.get(id) {
        target.push(name);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Playtest {
    pub policy: PlayPolicy,
    pub limit: usize,
    pub visits: Vec<PlayVisit>,
    pub stop: PlayStop,
}

impl Reader {
    // Caller holds the shared snapshot lock.
    pub(super) fn verify_play_snapshot(&self, root: &Path) -> Result<()> {
        let current = Self::read_snapshot(root)?;
        ensure!(
            self.book == current.book
                && self.structure == current.structure
                && self.prose == current.prose,
            "Manuscript changed. Restart preview before running playtests."
        );
        Ok(())
    }

    /// An author may keep a preview open across external changes. Never
    /// silently run against a different book from the one being inspected.
    pub(super) fn playtest_contracts(
        &self,
        root: &Path,
        limit: usize,
    ) -> Result<BTreeMap<String, PassageContract>> {
        ensure!(
            (1..=512).contains(&limit),
            "Choose a limit between 1 and 512 visits."
        );
        Self::with_snapshot_lock(root, || {
            self.verify_play_snapshot(root)?;
            ensure!(
                self.entry().is_some(),
                "Set the entry scene before running playtests."
            );
            contracts::all(root)
        })
    }

    pub fn playtest(&self, root: &Path, policy: PlayPolicy, limit: usize) -> Result<Playtest> {
        let contracts = self.playtest_contracts(root, limit)?;
        Ok(self.walk_policy(policy, limit, &contracts))
    }

    pub fn playtests(&self, root: &Path, limit: usize) -> Result<[Playtest; 3]> {
        let contracts = self.playtest_contracts(root, limit)?;
        Ok([PlayPolicy::First, PlayPolicy::Last, PlayPolicy::Explore]
            .map(|policy| self.walk_policy(policy, limit, &contracts)))
    }

    pub(super) fn walk_policy(
        &self,
        policy: PlayPolicy,
        limit: usize,
        contracts: &BTreeMap<String, PassageContract>,
    ) -> Playtest {
        let mut visits = Vec::new();
        let graph = self.structure.as_ref();
        let titles = self
            .book
            .scenes
            .iter()
            .map(|s| (s.id.as_str(), (s.title.as_str(), s.day)))
            .collect::<BTreeMap<_, _>>();
        let mut scene = self.entry().unwrap_or_default();
        let mut state = RouteState::default();
        let mut trace = contracts::FlagTrace::default();
        let mut emotions = contracts::EmotionTrace::default();
        let mut items_gained = Vec::new();
        let mut items_lost = Vec::new();
        let mut passages = BTreeMap::new();
        let mut seen = BTreeMap::new();
        let mut reached = BTreeSet::new();
        let mut work = 100_000usize;
        let mut bytes = 4 * 1024 * 1024usize;
        let stop = 'walk: loop {
            if visits.is_empty()
                && let Some(graph) = graph
            {
                let Some(rest) =
                    work.checked_sub(graph.discoveries.get(scene).map_or(0, BTreeSet::len))
                else {
                    break PlayStop::WorkLimit;
                };
                work = rest;
                state.enter_recording(graph, scene, |effect| {
                    trace.record(visits.len() + 1, effect);
                    record_items(graph, effect, &mut items_gained, &mut items_lost);
                });
            }
            let Some(&(title, day)) = titles.get(scene) else {
                break PlayStop::MissingScene(scene.into());
            };
            let Ok(markdown) = self.render_visit(scene, &state) else {
                break PlayStop::StalePassage(scene.into());
            };
            let item_bytes = items_gained
                .iter()
                .chain(&items_lost)
                .map(|s| s.len())
                .sum::<usize>();
            let Some(rest) =
                bytes.checked_sub(scene.len() + title.len() + markdown.len() + item_bytes)
            else {
                break PlayStop::WorkLimit;
            };
            bytes = rest;
            let Some(rest) =
                work.checked_sub(1 + state.flags.len() + state.links.len() + state.counters.len())
            else {
                break PlayStop::WorkLimit;
            };
            work = rest;
            let linear;
            let (choices, ending) = if let Some(g) = graph {
                (
                    g.choices.get(scene).map_or(&[][..], Vec::as_slice),
                    g.endings.contains(scene),
                )
            } else {
                linear = self.linear_choice(scene);
                (linear.as_slice(), linear.is_none())
            };
            let mut offered = Vec::new();
            for (position, choice) in choices.iter().enumerate() {
                let rules = &choice.rules;
                let Some(rest) = work.checked_sub(
                    1 + choice.requires.len()
                        + rules.forbids.len()
                        + rules.requires_relationships.len(),
                ) else {
                    break 'walk PlayStop::WorkLimit;
                };
                work = rest;
                if state.allows(choice) {
                    let Some(rest) = bytes.checked_sub(choice.label.len() + choice.to.len() + 48)
                    else {
                        break 'walk PlayStop::WorkLimit;
                    };
                    bytes = rest;
                    offered.push(position);
                }
            }
            let contract = if let Some(rule) = contracts.get(scene) {
                let labels = offered.iter().map(|&i| choices[i].label.as_str()).collect();
                let Ok(mut check) = rule.check_visit(
                    visits.len() + 1,
                    &state.flags,
                    &trace,
                    graph.map(|graph| &graph.inventory_items),
                    &labels,
                    &mut bytes,
                ) else {
                    break PlayStop::WorkLimit;
                };
                let Ok(emotion_checks) = emotions.visit(visits.len() + 1, Some(rule), &mut bytes)
                else {
                    break PlayStop::WorkLimit;
                };
                check.emotions = emotion_checks;
                Some(check)
            } else {
                None
            };
            let first = *passages.entry(markdown).or_insert(visits.len() + 1);
            visits.push(PlayVisit {
                day,
                repeated_from: (first <= visits.len() && !markdown.trim().is_empty())
                    .then_some(first),
                contract,
                scene: scene.into(),
                title: title.into(),
                markdown: markdown.into(),
                offered: offered.iter().map(|&i| choices[i].label.clone()).collect(),
                destinations: offered.iter().map(|&i| choices[i].to.clone()).collect(),
                blocked: choices.len() - offered.len(),
                items_gained: std::mem::take(&mut items_gained)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                items_lost: std::mem::take(&mut items_lost)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                chosen: None,
                chosen_slot: None,
            });
            // A legacy graph can mark a scene as an ending while retaining
            // outgoing links. Preview still lets readers take unlocked links.
            if ending && offered.is_empty() {
                break PlayStop::Ending;
            }
            if choices.is_empty() {
                break PlayStop::DeadEnd;
            }
            if offered.is_empty() {
                break PlayStop::Blocked;
            }
            reached.insert(scene);
            // This set grows monotonically within a run. Equal sizes therefore
            // imply identical sets at the two visits being compared.
            let memory = if policy == PlayPolicy::Explore {
                reached.len()
            } else {
                0
            };
            if let Some(first_visit) = seen.insert((scene, state.clone(), memory), visits.len()) {
                break PlayStop::Loop { first_visit };
            }
            if visits.len() >= limit {
                break PlayStop::VisitLimit;
            }
            let index = match policy {
                PlayPolicy::First => 0,
                PlayPolicy::Last => offered.len() - 1,
                PlayPolicy::Explore => offered
                    .iter()
                    .position(|&i| !reached.contains(choices[i].to.as_str()))
                    .unwrap_or(0),
            };
            let selected = &choices[offered[index]];
            if let Some(g) = graph {
                let rules = &selected.rules;
                let Some(rest) = work.checked_sub(
                    rules.grant.len()
                        + rules.remove.len()
                        + rules.relationships.len()
                        + g.discoveries.get(&selected.to).map_or(0, BTreeSet::len),
                ) else {
                    break PlayStop::WorkLimit;
                };
                work = rest;
                state.follow_recording(g, &g.choices[scene][offered[index]], |effect| {
                    trace.record(visits.len() + 1, effect);
                    record_items(g, effect, &mut items_gained, &mut items_lost);
                });
            }
            if let Some(visit) = visits.last_mut() {
                visit.chosen = Some(index);
                visit.chosen_slot = Some(offered[index]);
            }
            // Borrow the next id from the snapshot, including for generated
            // linear choices, whose labels and destinations are temporary.
            let Some((next, _)) = titles.get_key_value(selected.to.as_str()) else {
                break PlayStop::MissingScene(selected.to.clone());
            };
            scene = next;
        };
        Playtest {
            policy,
            limit,
            visits,
            stop,
        }
    }
}
