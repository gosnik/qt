//! Expand only the states that affect future navigation. Diagnostics and
//! cross-route knowledge comparisons use the same reachable transitions.
use super::*;
use std::rc::Rc;

pub(crate) struct PathNode<'a> {
    pub scene: &'a str,
    pub exits: Vec<(usize, usize)>,
    pub(crate) state: Rc<RouteState<'a>>,
    via: Option<(usize, usize, &'a str)>,
}

impl StoryStructure {
    pub(crate) fn paths<'a>(
        &'a self,
        ids: &BTreeSet<String>,
        extra: &BTreeSet<String>,
    ) -> Result<Vec<PathNode<'a>>> {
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
        // Keep only flags that distinguish visits for this projection.
        let trim = |state: &mut RouteState<'a>| {
            state
                .flags
                .retain(|f| needed.flags.contains(f) || extra.contains(*f));
            state
                .links
                .retain(|pair, _| needed.links.contains_key(pair));
        };
        let mut initial = RouteState::default();
        initial.enter(self, entry);
        trim(&mut initial);
        let first = Rc::new(initial);
        let mut seen = BTreeMap::from([((entry, first.clone()), 0)]);
        let mut pending = VecDeque::from([(0, first.clone())]);
        let mut nodes = vec![PathNode {
            scene: entry,
            state: first,
            exits: vec![],
            via: None,
        }];
        let mut cost = 0usize;
        while let Some((index, state)) = pending.pop_front() {
            let from = nodes[index].scene;
            for (slot, choice) in self.choices.get(from).into_iter().flatten().enumerate() {
                // Bound both branching and the amount of retained state. An
                // incomplete search must never produce "impossible" verdicts.
                // Count repeated work even when the next state is trimmed
                // or merged (e.g. a hub granting many unused discoveries).
                let rules = &choice.rules;
                cost += 1
                    + state.flags.len()
                    + state.links.len()
                    + state.counters.len()
                    + choice.requires.len()
                    + rules.forbids.len()
                    + rules.requires_relationships.len()
                    + rules.grant.len()
                    + rules.remove.len()
                    + rules.relationships.len()
                    + usize::from(rules.counter.is_some())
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
                        state: next.clone(),
                        exits: vec![],
                        via: Some((index, slot, &choice.label)),
                    });
                    pending.push_back((dest, next));
                    dest
                });
                nodes[index].exits.push((slot, dest));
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
        if connected.is_empty()
            || (self.variants.is_empty()
                && !self.choices.values().flatten().any(Choice::conditional))
        {
            return;
        }
        let nodes = match self.paths(
            ids,
            &self
                .variants
                .values()
                .map(|v| v.prose().flag.clone())
                .collect(),
        ) {
            Ok(nodes) => nodes,
            Err(e) => {
                diagnostics.push(Diagnostic::global("", e.to_string()));
                return;
            }
        };
        let mut reached = BTreeSet::new();
        let mut taken = BTreeSet::new();
        let mut stuck = BTreeSet::new();
        // Several blocked scenes can share a very long prefix. Bound the
        // aggregate report size without losing the start of every long path.
        let mut witness_bytes = 1_000_000usize;
        let mut passages = BTreeMap::<&str, [Option<usize>; 2]>::new();
        let mut omitted = false;
        for (index, node) in nodes.iter().enumerate() {
            if let Some(v) = self.variants.get(node.scene) {
                let selected = node.state.flags.contains(v.prose().flag.as_str());
                passages.entry(node.scene).or_default()[usize::from(selected)].get_or_insert(index);
            }
            reached.insert(node.scene);
            taken.extend(node.exits.iter().map(|(slot, _)| (node.scene, *slot)));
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
            let Some(path) = witness(&nodes, index, &mut witness_bytes) else {
                if !omitted {
                    diagnostics.push(Diagnostic::global(
                        "",
                        "Additional blocked paths omitted because the report is too large.",
                    ));
                    omitted = true;
                }
                diagnostics.push(Diagnostic::for_scene(
                    node.scene,
                    pointer(&["choices", node.scene]),
                    format!(
                        "All exits blocked at `{}` on at least one path.",
                        node.scene
                    ),
                    "All exits blocked on at least one path.",
                ));
                continue;
            };
            diagnostics.push(Diagnostic::for_scene(
                node.scene,
                pointer(&["choices", node.scene]),
                format!("All exits blocked at `{}` on path {}.", node.scene, path),
                "All exits blocked on at least one path.",
            ));
        }
        for (scene, arrivals) in passages {
            let (index, missing, condition) = match arrivals {
                [Some(i), None] => (i, "Alternate", "absent"),
                [None, Some(i)] => (i, "Original", "present"),
                _ => continue,
            };
            let flag = &self.variants[scene].prose().flag;
            let example = witness(&nodes, index, &mut witness_bytes)
                .map(|path| format!("Example path · {path}"))
                .unwrap_or_else(|| "Example omitted at the report limit.".into());
            let message = format!(
                "{missing} passage unreachable. Discovery `{flag}` is always {condition}. {example}"
            );
            diagnostics.push(Diagnostic::for_scene(
                scene,
                pointer(&["variants", scene]),
                format!("Scene `{scene}` · {message}"),
                message,
            ));
        }
        for id in connected {
            if !reached.contains(id.as_str()) {
                diagnostics.push(Diagnostic::for_scene(
                    id,
                    pointer(&["choices", id]),
                    format!("Scene `{id}` is linked but unreachable under the choice rules."),
                    "Blocked by earlier choices.",
                ));
                continue;
            }
            for (slot, choice) in self.choices.get(id).into_iter().flatten().enumerate() {
                if ids.contains(&choice.to) && !taken.contains(&(id.as_str(), slot)) {
                    diagnostics.push(Diagnostic::for_scene(
                        id,
                        pointer(&["choices", id, &slot.to_string()]),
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

fn witness(nodes: &[PathNode<'_>], mut cursor: usize, budget: &mut usize) -> Option<String> {
    let mut path = Vec::new();
    while let Some((previous, _, label)) = nodes[cursor].via {
        *budget = budget.saturating_sub(label.len() + " → ".len());
        if *budget == 0 {
            return None;
        }
        path.push(label);
        cursor = previous;
    }
    *budget = budget.saturating_sub(nodes[0].scene.len());
    if *budget == 0 {
        return None;
    }
    path.push(nodes[0].scene);
    path.reverse();
    Some(path.join(" → "))
}

impl PathNode<'_> {
    pub(crate) fn coverage_previous(&self) -> Option<(usize, usize)> {
        self.via.map(|(parent, slot, _)| (parent, slot))
    }

    // Show manuscript ordinals even when locked choices are hidden by the reader.
    pub(crate) fn coverage_path(
        nodes: &[Self],
        mut at: usize,
        bytes: &mut usize,
    ) -> Option<String> {
        let mut steps = Vec::new();
        while let Some((parent, slot, label)) = nodes[at].via {
            *bytes = bytes.checked_sub(label.len() + 32)?;
            steps.push(format!("#{} {label}", slot + 1));
            at = parent;
        }
        *bytes = bytes.checked_sub(nodes[at].scene.len())?;
        steps.push(nodes[at].scene.to_owned());
        steps.reverse();
        Some(steps.join(" → "))
    }
}
