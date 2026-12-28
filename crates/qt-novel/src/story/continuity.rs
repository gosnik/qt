//! Evaluate the same discovery conditions on one traversal and across a graph.
use super::*;
use crate::StoryStructure;
use std::collections::{BTreeSet, VecDeque};

/// A scoped viewpoint never includes undiscovered claims.
#[derive(Clone, Debug)]
pub enum Viewpoint {
    Reader,
    Character(String),
}

impl Viewpoint {
    fn name(&self) -> &str {
        match self {
            Self::Reader => "the reader",
            Self::Character(name) => name.trim(),
        }
    }
}

/// One bit per required event (e.g. any source of the subject). The set of
/// requirements is bounded by the fixed note, subject and character schemas.
#[derive(Default)]
struct Conditions {
    events: BTreeMap<String, u16>,
    required: u16,
    linked: u16,
    direct: u16,
    next: u32,
}

impl Conditions {
    fn event(&mut self, ids: impl IntoIterator<Item = String>) -> u16 {
        let bit = 1 << self.next;
        self.next += 1;
        for id in ids {
            *self.events.entry(id).or_default() |= bit;
        }
        bit
    }

    fn visibility(&mut self, item: &Value, require_source: bool) -> u16 {
        let mut mask = 0;
        let evidence = sources(item);
        if require_source || !evidence.is_empty() {
            mask |= self.event(evidence);
        }
        for field in ["scene", "opened_scene"] {
            if let Some(id) = item[field].as_str() {
                mask |= self.event([id.into()]);
            }
        }
        mask
    }

    fn known(&self, state: u16) -> bool {
        state & self.required == self.required
            && (state & self.direct != 0
                || (self.linked != 0 && state & self.linked == self.linked))
    }

    // Explore (scene, acquired events) pairs. Continue beyond the selected
    // scene so a later return through a loop also counts as a possible route.
    fn frequency(
        &self,
        paths: &[crate::structure::PathNode<'_>],
        end: &str,
    ) -> Result<&'static str> {
        let mut pending = VecDeque::from([(0usize, 0u16)]);
        let mut seen = BTreeSet::new();
        let (mut yes, mut no) = (false, false);
        let mut traversed = 0;
        while let Some((index, prior)) = pending.pop_front() {
            let node = &paths[index];
            let state = prior | self.events.get(node.scene).copied().unwrap_or_default();
            if !seen.insert((index, state)) {
                continue;
            }
            if node.scene == end {
                if self.known(state) {
                    yes = true;
                } else {
                    no = true;
                }
                if yes && no {
                    return Ok("Sometimes");
                }
            }
            traversed += node.exits.len();
            anyhow::ensure!(
                traversed <= 1_000_000,
                "Too many combinations of discoveries to compare these routes."
            );
            pending.extend(node.exits.iter().map(|(_, dest)| (*dest, state)));
        }
        Ok(if yes { "Always" } else { "Never" })
    }
}

/// Only the explicit author comparison may enumerate unvisited claims.
pub(crate) fn route_report(
    root: &Path,
    book: &Book,
    graph: Option<&StoryStructure>,
    visited: &[String],
    viewpoint: Option<&Viewpoint>,
    compare: bool,
) -> Result<String> {
    if let Some(Viewpoint::Character(name)) = viewpoint {
        anyhow::ensure!(!name.trim().is_empty(), "Enter a character name or @ID");
    }
    let first = visited.first().context("Empty reading route")?;
    let last = visited.last().context("Empty reading route")?;
    let paths = if compare {
        graph
            .map(|g| g.paths(&book.scenes.iter().map(|s| s.id.clone()).collect()))
            .transpose()?
    } else {
        None
    };
    let mut data = load_notes(root)?;
    entities::resolve(&mut data, None)?;
    let map = entities::entity_map(&data)?;
    if let Some(Viewpoint::Character(name)) = viewpoint
        && !name.trim().starts_with('@')
        && map
            .values()
            .filter(|entity| {
                entity["kind"] == "character"
                    && text(entity, "name").to_lowercase() == name.trim().to_lowercase()
            })
            .take(2)
            .count()
            > 1
    {
        bail!("Multiple characters share this name. Use @ID.");
    }
    let mut lines = vec![match viewpoint {
        None => "Author continuity on this route".to_owned(),
        Some(v) if compare => format!(
            "Author comparison for {} at {last} (includes spoilers)",
            v.name()
        ),
        Some(v) => format!("Knowledge for {}:", v.name()),
    }];
    let mut unique = BTreeSet::new();
    let route = visited
        .iter()
        .filter(|id| unique.insert(id.as_str()))
        .collect::<Vec<_>>();
    let on_route = |ids: &[String]| {
        route
            .iter()
            .filter(|s| ids.contains(s))
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    for note in array(&data, "notes") {
        if state(&note) != "approved" {
            continue;
        }
        let mut test = Conditions::default();
        test.required = test.visibility(&note, true);
        if let Some(subject) = note["subject_id"].as_str().and_then(|id| map.get(id)) {
            test.required |= test.visibility(subject, false);
        }
        let mut direct = Vec::new();
        let mut linked = Vec::new();
        let mut profile = None;
        match viewpoint {
            None => direct.push(first.clone()),
            Some(Viewpoint::Reader) => direct.extend(
                array(&note, "reader_at")
                    .iter()
                    .filter_map(|id| id.as_str().map(str::to_owned)),
            ),
            Some(Viewpoint::Character(name)) => {
                let name = name.trim();
                let query = if name.starts_with('@') {
                    name.to_owned()
                } else {
                    name.to_lowercase()
                };
                for k in array(&note, "known_by") {
                    if !matches_identity(&k, "character", "character_id", &query) {
                        continue;
                    }
                    if let Some(entity) = k["character_id"].as_str().and_then(|id| map.get(id)) {
                        anyhow::ensure!(
                            profile.is_none_or(|p| p == *entity),
                            "Multiple characters share this name. Use @ID."
                        );
                        profile = Some(*entity);
                        linked.push(text(&k, "scene"));
                    } else {
                        direct.push(text(&k, "scene"));
                    }
                }
            }
        }
        test.direct = test.event(direct.clone());
        if let Some(p) = profile {
            test.linked = test.visibility(p, false) | test.event(linked.clone());
        }
        let selected = route
            .iter()
            .filter_map(|s| test.events.get(*s))
            .fold(0, |a, b| a | b);
        let known = test.known(selected);
        if !known && !compare {
            continue;
        }
        let frequency = match &paths {
            Some(edges) => format!("{} · ", test.frequency(edges, last)?),
            None if compare => {
                if known {
                    "Always · ".into()
                } else {
                    "Never · ".into()
                }
            }
            None => String::new(),
        };
        let detail = if !known {
            "undiscovered on this route".to_owned()
        } else {
            let evidence = on_route(&sources(&note));
            if viewpoint.is_none() {
                format!("evidence: {evidence}")
            } else {
                if test.linked != 0 && selected & test.linked == test.linked {
                    direct.extend(linked);
                }
                format!("learned in {} [evidence: {evidence}]", on_route(&direct))
            }
        };
        lines.push(format!("- {frequency}{} · {detail}", label(&note)));
    }
    if lines.len() == 1 {
        lines.push("- No sourced knowledge on this route.".to_owned());
    }
    Ok(lines.join("\n"))
}
