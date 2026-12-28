//! Expand only the states that affect future navigation. Diagnostics and
//! cross-route knowledge comparisons use the same reachable transitions.
use super::*;
use std::rc::Rc;

pub(crate) struct PathNode<'a> {
    pub scene: &'a str,
    pub exits: Vec<(&'a str, usize)>,
    via: Option<(usize, &'a str)>,
}

impl StoryStructure {
    pub(crate) fn paths<'a>(&'a self, ids: &BTreeSet<String>) -> Result<Vec<PathNode<'a>>> {
        let entry = self
            .entry
            .as_deref()
            .filter(|id| ids.contains(*id))
            .context("Missing graph entry")?;
        let mut needed = RouteState::default();
        for c in self.choices.values().flatten() {
            needed.flags.extend(
                c.requires
                    .iter()
                    .chain(&c.rules.forbids)
                    .map(String::as_str),
            );
            for pair in c.rules.requires_relationships.keys() {
                needed.links.insert(pair, "");
            }
        }
        let trim = |state: &mut RouteState<'a>| {
            state.flags.retain(|f| needed.flags.contains(f));
            state
                .links
                .retain(|pair, _| needed.links.contains_key(pair));
        };
        let mut initial = RouteState::default();
        initial.enter(self, entry);
        trim(&mut initial);
        let first = Rc::new(initial);
        let mut seen = BTreeMap::from([((entry, first.clone()), 0)]);
        let mut pending = VecDeque::from([(0, first)]);
        let mut nodes = vec![PathNode {
            scene: entry,
            exits: vec![],
            via: None,
        }];
        let mut cost = 0usize;
        while let Some((index, state)) = pending.pop_front() {
            let from = nodes[index].scene;
            for choice in self.choices.get(from).into_iter().flatten() {
                // Bound both branching and the amount of retained state. An
                // incomplete search must never produce "impossible" verdicts.
                // Count repeated work even when the next state is trimmed
                // or merged (e.g. a hub granting many unused discoveries).
                let rules = &choice.rules;
                cost += 1
                    + state.flags.len()
                    + state.links.len()
                    + choice.requires.len()
                    + rules.forbids.len()
                    + rules.requires_relationships.len()
                    + rules.grant.len()
                    + rules.remove.len()
                    + rules.relationships.len()
                    + self.discoveries.get(&choice.to).map_or(0, BTreeSet::len);
                ensure!(
                    cost <= 1_000_000 && nodes.len() <= 100_000,
                    "Route analysis incomplete. Too many combinations of discoveries and relationships."
                );
                if !ids.contains(&choice.to) || !state.allows(choice) {
                    continue;
                }
                let mut next = state.as_ref().clone();
                next.follow(self, choice);
                trim(&mut next);
                let to = choice.to.as_str();
                let next = Rc::new(next);
                let dest = *seen.entry((to, next.clone())).or_insert_with(|| {
                    let dest = nodes.len();
                    nodes.push(PathNode {
                        scene: to,
                        exits: vec![],
                        via: Some((index, &choice.label)),
                    });
                    pending.push_back((dest, next));
                    dest
                });
                nodes[index].exits.push((&choice.label, dest));
            }
        }
        Ok(nodes)
    }

    pub(super) fn blocked_routes(
        &self,
        ids: &BTreeSet<String>,
        connected: &BTreeSet<String>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if connected.is_empty() || !self.choices.values().flatten().any(Choice::conditional) {
            return;
        }
        let nodes = match self.paths(ids) {
            Ok(nodes) => nodes,
            Err(e) => {
                diagnostics.push(Diagnostic::global(e.to_string()));
                return;
            }
        };
        let mut reached = BTreeSet::new();
        let mut taken = BTreeSet::new();
        let mut stuck = BTreeSet::new();
        // Several blocked scenes can share a very long prefix. Bound the
        // aggregate report size without losing the start of every long path.
        let mut witness_bytes = 1_000_000usize;
        let mut omitted = false;
        for (index, node) in nodes.iter().enumerate() {
            reached.insert(node.scene);
            taken.extend(node.exits.iter().map(|(label, _)| (node.scene, *label)));
            let Some(choices) = self.choices.get(node.scene) else {
                continue;
            };
            if !node.exits.is_empty()
                || choices.is_empty()
                || self.endings.contains(node.scene)
                || !choices.iter().any(|c| ids.contains(&c.to))
                || !stuck.insert(node.scene)
            {
                continue;
            }
            let mut path = vec![];
            let mut cursor = index;
            while let Some((previous, label)) = nodes[cursor].via {
                witness_bytes = witness_bytes.saturating_sub(label.len() + " → ".len());
                if witness_bytes == 0 {
                    break;
                }
                path.push(label);
                cursor = previous;
            }
            if cursor != 0 {
                if !omitted {
                    diagnostics.push(Diagnostic::global(
                        "Additional blocked paths omitted because the report is too large.",
                    ));
                    omitted = true;
                }
                diagnostics.push(Diagnostic::for_scene(
                    node.scene,
                    format!(
                        "All exits blocked at `{}` on at least one path.",
                        node.scene
                    ),
                    "All exits blocked on at least one path.",
                ));
                continue;
            }
            path.push(nodes[0].scene);
            path.reverse();
            diagnostics.push(Diagnostic::for_scene(
                node.scene,
                format!(
                    "All exits blocked at `{}` on path {}.",
                    node.scene,
                    path.join(" → ")
                ),
                "All exits blocked on at least one path.",
            ));
        }
        for id in connected {
            if !reached.contains(id.as_str()) {
                diagnostics.push(Diagnostic::for_scene(
                    id,
                    format!("Scene `{id}` is linked but unreachable under the choice rules."),
                    "Blocked by earlier choices.",
                ));
                continue;
            }
            for choice in self.choices.get(id).into_iter().flatten() {
                if ids.contains(&choice.to)
                    && !taken.contains(&(id.as_str(), choice.label.as_str()))
                {
                    diagnostics.push(Diagnostic::for_scene(
                        id,
                        format!(
                            "Choice `{}` from `{id}` is never available{}.",
                            choice.label,
                            choice.description()
                        ),
                        format!("Always locked: {}", choice.label),
                    ));
                }
            }
        }
    }
}
