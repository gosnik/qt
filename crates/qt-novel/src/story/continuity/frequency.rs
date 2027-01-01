//! Bounded author-only comparison of knowledge on reachable route histories.
use super::*;
use std::collections::VecDeque;

const WORK: usize = 1_000_000;
const STATES: usize = 100_000;
const WITNESS_BYTES: usize = 64 * 1024;
const PATH_BYTES: usize = 4096;
const PATH_STEPS: usize = 256;

/// Shared across every note in one comparison, including unsuccessful searches.
pub(super) struct Budget {
    work: usize,
    witness_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            work: WORK,
            witness_bytes: WITNESS_BYTES,
        }
    }
}

impl Budget {
    fn spend(&mut self, work: usize) -> bool {
        match self.work.checked_sub(work) {
            Some(left) => {
                self.work = left;
                true
            }
            None => {
                self.work = 0;
                false
            }
        }
    }
}

struct State {
    node: usize,
    bits: u16,
    // Parent state and original choice slot in the parent scene.
    parent: Option<(usize, usize)>,
}

fn witness(
    paths: &[crate::structure::PathNode<'_>],
    states: &[State],
    mut at: usize,
    budget: &mut Budget,
) -> Option<String> {
    let mut steps = Vec::new();
    let mut size = 0usize;
    while let Some((parent, slot)) = states[at].parent {
        if steps.len() >= PATH_STEPS || !budget.spend(1) {
            return None;
        }
        let scene = paths[states[at].node].scene;
        size = size.checked_add(scene.len() + 24)?;
        if size > PATH_BYTES {
            return None;
        }
        steps.push((slot, scene));
        at = parent;
    }
    let first = paths[states[at].node].scene;
    size = size.checked_add(first.len())?;
    if size > PATH_BYTES || size > budget.witness_bytes {
        return None;
    }
    budget.witness_bytes -= size;
    let mut out = first.to_owned();
    for (slot, scene) in steps.into_iter().rev() {
        use std::fmt::Write as _;
        write!(
            &mut out,
            " —#{slot_plus_one}→ {scene}",
            slot_plus_one = slot + 1
        )
        .ok()?;
    }
    Some(out)
}

impl Conditions {
    /// The first element is a display label. The second contains author-only
    /// witness details to append after the claim. Incomplete is never a verdict.
    pub(super) fn frequency(
        &self,
        paths: &[crate::structure::PathNode<'_>],
        end: &str,
        budget: &mut Budget,
    ) -> (&'static str, String) {
        let incomplete = || {
            (
                "Incomplete",
                "route search or witness limit reached".to_owned(),
            )
        };
        let Some(first) = paths.first() else {
            return incomplete();
        };
        if !budget.spend(1) {
            return incomplete();
        }
        let bits = self.advance(0, first.scene, &first.state.flags);
        let mut states = vec![State {
            node: 0,
            bits,
            parent: None,
        }];
        let mut seen = BTreeSet::from([(0usize, bits)]);
        let mut pending = VecDeque::from([0usize]);
        let (mut yes, mut no) = (None, None);
        while let Some(at) = pending.pop_front() {
            if !budget.spend(1) {
                return incomplete();
            }
            let current = &states[at];
            let node = &paths[current.node];
            let bits = current.bits;
            if node.scene == end {
                if self.known(bits) {
                    yes.get_or_insert(at);
                } else {
                    no.get_or_insert(at);
                }
                if let (Some(yes), Some(no)) = (yes, no) {
                    let Some(known) = witness(paths, &states, yes, budget) else {
                        return incomplete();
                    };
                    let Some(unknown) = witness(paths, &states, no, budget) else {
                        return incomplete();
                    };
                    return ("Sometimes", format!("known: {known}\n  unknown: {unknown}"));
                }
            }
            for &(slot, dest) in &node.exits {
                // Charge every edge before computing or enqueuing it, including
                // transitions that merge into an already discovered state.
                if !budget.spend(2) {
                    return incomplete();
                }
                let next = &paths[dest];
                let next_bits = self.advance(bits, next.scene, &next.state.flags);
                if seen.insert((dest, next_bits)) {
                    if states.len() >= STATES {
                        return incomplete();
                    }
                    let index = states.len();
                    states.push(State {
                        node: dest,
                        bits: next_bits,
                        parent: Some((at, slot)),
                    });
                    pending.push_back(index);
                }
            }
        }
        match (yes, no) {
            (Some(_), None) => ("Always", String::new()),
            (None, Some(_)) => ("Never", String::new()),
            _ => ("Incomplete", "selected scene was not reached".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoryStructure;

    fn graph() -> Result<StoryStructure> {
        let mut graph = StoryStructure::default();
        graph.set_entry("start");
        for (from, label, to) in [
            ("start", "Learn", "source"),
            ("start", "Skip", "merge"),
            ("start", "Other", "merge"),
            ("source", "Continue", "merge"),
            ("merge", "Return", "start"),
        ] {
            graph.add_choice(from, label, to)?;
        }
        Ok(graph)
    }

    #[test]
    fn equal_state_merge_and_loop_have_distinct_choice_witnesses() -> Result<()> {
        let graph = graph()?;
        let ids = ["start", "source", "merge"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        let paths = graph.paths(&ids, &BTreeSet::new())?;
        let mut conditions = Conditions::default();
        conditions.direct = conditions.event(["source".to_owned()]);
        let (label, evidence) = conditions.frequency(&paths, "merge", &mut Budget::default());
        assert_eq!(label, "Sometimes");
        assert!(
            evidence.contains("known: start —#1→ source —#1→ merge"),
            "{evidence}"
        );
        assert!(evidence.contains("unknown: start —#2→ merge"), "{evidence}");
        // Returning to the start after learning is also a distinct history.
        assert_eq!(
            conditions
                .frequency(&paths, "start", &mut Budget::default())
                .0,
            "Sometimes"
        );
        Ok(())
    }

    #[test]
    fn budget_is_shared_and_never_turns_a_partial_search_into_a_verdict() -> Result<()> {
        let graph = graph()?;
        let ids = ["start", "source", "merge"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        let paths = graph.paths(&ids, &BTreeSet::new())?;
        let mut conditions = Conditions::default();
        conditions.direct = conditions.event(["source".to_owned()]);
        let mut budget = Budget {
            work: 5,
            witness_bytes: WITNESS_BYTES,
        };
        assert_eq!(
            conditions.frequency(&paths, "merge", &mut budget).0,
            "Incomplete"
        );
        assert_eq!(
            conditions.frequency(&paths, "source", &mut budget).0,
            "Incomplete"
        );
        let mut budget = Budget {
            work: WORK,
            witness_bytes: 0,
        };
        assert_eq!(
            conditions.frequency(&paths, "merge", &mut budget).0,
            "Incomplete"
        );
        Ok(())
    }

    #[test]
    fn complete_search_distinguishes_universal_and_absent_knowledge() -> Result<()> {
        let graph = graph()?;
        let ids = ["start", "source", "merge"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        let paths = graph.paths(&ids, &BTreeSet::new())?;
        let mut conditions = Conditions::default();
        conditions.direct = conditions.event(["start".to_owned()]);
        let mut budget = Budget::default();
        assert_eq!(
            conditions.frequency(&paths, "merge", &mut budget).0,
            "Always"
        );
        let mut absent = Conditions::default();
        absent.direct = absent.event(["missing".to_owned()]);
        assert_eq!(absent.frequency(&paths, "merge", &mut budget).0, "Never");
        assert_eq!(
            absent.frequency(&paths, "missing", &mut budget).0,
            "Incomplete"
        );
        Ok(())
    }
}
