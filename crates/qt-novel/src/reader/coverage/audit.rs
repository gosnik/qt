//! Author-only checks of every reachable arrival edge in the bounded state graph.
use super::*;
use crate::{reader::contracts::FlagTrace, structure::RouteState};
use anyhow::{Context, Result, ensure};

#[derive(Default, Debug)]
pub struct ArrivalAudit {
    pub checked: usize,
    pub incomplete: Option<String>,
    pub omitted: usize,
    pub findings: Vec<ArrivalFinding>,
}

#[derive(Debug)]
pub struct ArrivalFinding {
    pub scene: String,
    pub title: String,
    pub witness: String,
    pub concerns: Vec<String>,
    pub flashback: Option<(i32, i32)>,
    pub alternate: bool,
}

fn charge(work: &mut usize, amount: usize) -> Result<()> {
    *work = work
        .checked_sub(amount)
        .context("Arrival audit incomplete. Too much route work.")?;
    Ok(())
}

// paths() first collects global guard dependencies. Bound that initial pass as
// well as the repeated edge work inside the search.
pub(super) fn check_graph_budget(graph: &StoryStructure) -> Result<()> {
    let mut work = 100_000;
    charge(
        &mut work,
        graph.discoveries.len() + graph.variants.len() + graph.inventory_items.len(),
    )?;
    for flags in graph.discoveries.values() {
        charge(&mut work, flags.len())?;
    }
    for choices in graph.choices.values() {
        charge(&mut work, 1 + choices.len())?;
        for choice in choices {
            let rules = &choice.rules;
            charge(
                &mut work,
                choice.requires.len()
                    + rules.forbids.len()
                    + rules.grant.len()
                    + rules.remove.len()
                    + rules.requires_relationships.len()
                    + rules.relationships.len(),
            )?;
        }
    }
    Ok(())
}

pub(super) fn build<'a>(
    reader: &Reader,
    graph: &'a StoryStructure,
    ids: &BTreeSet<String>,
    navigation: &[PathNode<'a>],
    contracts: &BTreeMap<String, PassageContract>,
) -> ArrivalAudit {
    let result = (|| -> Result<ArrivalAudit> {
        check_graph_budget(graph)?;
        let extra = contracts
            .values()
            .flat_map(|c| c.requires.iter().chain(&c.forbids).chain(&c.outcomes))
            .chain(graph.inventory_items.keys())
            .chain(graph.variants.values().map(|v| &v.prose().flag))
            .cloned()
            .collect::<BTreeSet<_>>();
        if extra.is_empty() {
            Ok(arrivals(reader, graph, navigation, contracts))
        } else {
            let nodes = graph.paths(ids, &extra)?;
            Ok(arrivals(reader, graph, &nodes, contracts))
        }
    })();
    result.unwrap_or_else(|error| ArrivalAudit {
        incomplete: Some(error.to_string()),
        ..Default::default()
    })
}

// Replay the actual shortest prefix and its final edge for evidence. The
// destination node may have been merged with a different arrival.
fn trace_at<'a>(
    graph: &'a StoryStructure,
    nodes: &[PathNode<'a>],
    edge: Option<(usize, usize)>,
    work: &mut usize,
) -> Result<(RouteState<'a>, FlagTrace<'a>, usize)> {
    let mut steps = Vec::new();
    if let Some((mut from, slot)) = edge {
        steps.push((from, slot));
        while let Some((parent, slot)) = nodes[from].coverage_previous() {
            charge(work, 1)?;
            steps.push((parent, slot));
            from = parent;
        }
        steps.reverse();
    }
    let mut state = RouteState::default();
    let mut trace = FlagTrace::default();
    let entry = nodes.first().context("Missing audit entry.")?.scene;
    charge(work, graph.discoveries.get(entry).map_or(0, BTreeSet::len))?;
    state.enter_recording(graph, entry, |effect| trace.record(1, effect));
    for (i, (from, slot)) in steps.iter().enumerate() {
        let choice = &graph.choices[nodes[*from].scene][*slot];
        let rules = &choice.rules;
        charge(
            work,
            1 + state.flags.len()
                + state.links.len()
                + state.counters.len()
                + rules.grant.len()
                + rules.remove.len()
                + rules.relationships.len()
                + graph.discoveries.get(&choice.to).map_or(0, BTreeSet::len),
        )?;
        state.follow_recording(graph, choice, |effect| trace.record(i + 2, effect));
    }
    Ok((state, trace, steps.len() + 1))
}

fn witness(
    nodes: &[PathNode<'_>],
    graph: &StoryStructure,
    edge: Option<(usize, usize)>,
) -> Option<String> {
    let mut bytes = 4096usize;
    if let Some((from, slot)) = edge {
        let label = &graph.choices[nodes[from].scene][slot].label;
        bytes = bytes.checked_sub(label.len() + 32)?;
        let prefix = PathNode::coverage_path(nodes, from, &mut bytes)?;
        Some(format!("{prefix} → #{} {label}", slot + 1))
    } else {
        PathNode::coverage_path(nodes, 0, &mut bytes)
    }
}

fn arrivals<'a>(
    reader: &Reader,
    graph: &'a StoryStructure,
    nodes: &[PathNode<'a>],
    contracts: &BTreeMap<String, PassageContract>,
) -> ArrivalAudit {
    let mut audit = ArrivalAudit::default();
    let result = (|| -> Result<()> {
        ensure!(!nodes.is_empty(), "Arrival audit has no entry.");
        let scenes = reader
            .book
            .scenes
            .iter()
            .map(|s| (s.id.as_str(), s))
            .collect::<BTreeMap<_, _>>();
        let mut work = 2_000_000usize;
        let mut evidence = 2 * 1024 * 1024usize;
        let mut output = 1024 * 1024usize;
        let mut attempted = 0usize;
        let mut inspect = |dest: usize, edge: Option<(usize, usize)>| -> Result<()> {
            let node = &nodes[dest];
            let scene = scenes.get(node.scene).context("Missing audit scene.")?;
            let choices = graph.choices.get(node.scene).map_or(&[][..], Vec::as_slice);
            charge(&mut work, 1 + choices.len() + node.state.flags.len())?;
            let flashback = edge
                .and_then(|(from, _)| scenes.get(nodes[from].scene))
                .filter(|previous| previous.day > scene.day)
                .map(|previous| (previous.day, scene.day));
            let alternate = graph
                .variants
                .get(node.scene)
                .is_some_and(|v| node.state.flags.contains(v.prose().flag.as_str()));
            let mut concerns = Vec::new();
            if node.exits.is_empty() && !graph.endings.contains(node.scene) {
                concerns.push(
                    if choices.is_empty() {
                        "Route stops without an ending"
                    } else {
                        "All choices locked"
                    }
                    .into(),
                );
            }
            if let Some(contract) = contracts.get(node.scene) {
                charge(
                    &mut work,
                    contract.requires.len()
                        + contract.forbids.len()
                        + contract.outcomes.len()
                        + contract.choices.len(),
                )?;
                let (state, trace, visit) = trace_at(graph, nodes, edge, &mut work)?;
                let offered = node
                    .exits
                    .iter()
                    .map(|(slot, _)| choices[*slot].label.as_str())
                    .collect();
                let check = contract.check_visit(
                    visit,
                    &state.flags,
                    &trace,
                    Some(&graph.inventory_items),
                    &offered,
                    &mut evidence,
                )?;
                for (label, values) in [
                    ("Missing before entry", &check.missing),
                    ("Forbidden discovery present", &check.forbidden),
                    ("Unmet outcome", &check.unmet),
                    ("Expected choice unavailable", &check.unavailable),
                ] {
                    for value in values {
                        concerns.push(format!("{label} · {value}"));
                    }
                }
                concerns.extend(check.evidence);
            }
            audit.checked += 1;
            if concerns.is_empty() && flashback.is_none() && !alternate {
                return Ok(());
            }
            if attempted >= 512 {
                audit.omitted += 1;
                return Ok(());
            }
            attempted += 1;
            let Some(witness) = witness(nodes, graph, edge) else {
                audit.omitted += 1;
                return Ok(());
            };
            let size = node.scene.len()
                + scene.title.len()
                + witness.len()
                + concerns.iter().map(String::len).sum::<usize>()
                + 64;
            if audit.findings.len() >= 512 || size > output {
                audit.omitted += 1;
                return Ok(());
            }
            output -= size;
            audit.findings.push(ArrivalFinding {
                scene: node.scene.into(),
                title: scene.title.clone(),
                witness,
                concerns,
                flashback,
                alternate,
            });
            Ok(())
        };
        inspect(0, None)?;
        for (from, node) in nodes.iter().enumerate() {
            for &(slot, dest) in &node.exits {
                inspect(dest, Some((from, slot)))?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        audit.incomplete = Some(error.to_string());
    }
    audit
}
