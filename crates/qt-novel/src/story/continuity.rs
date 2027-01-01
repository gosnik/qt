//! Evaluate the same discovery conditions on one traversal and across a graph.
use super::condition::{Gate, Sources};
use super::*;
use crate::{Reader, ReadingRoute};
type Traversal<'a> = (&'a Reader, &'a ReadingRoute);
use std::collections::BTreeSet;
mod frequency;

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
    guard: Option<Gate>,
    guarded: u16,
    disclosures: u16,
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

    fn at(&self, scene: &str, flags: &BTreeSet<&str>) -> u16 {
        let bits = self.events.get(scene).copied().unwrap_or_default();
        if self
            .guard
            .as_ref()
            .is_some_and(|guard| !guard.eligible(scene, flags))
        {
            bits & !self.guarded
        } else {
            bits
        }
    }
    fn advance(&self, prior: u16, scene: &str, flags: &BTreeSet<&str>) -> u16 {
        // Local evidence is recomputed on each arrival. Keep previously
        // acquired subject/profile evidence outside the guarded bits.
        let prior = if self.guard.as_ref().is_some_and(Gate::passage) {
            prior & !self.guarded
        } else {
            prior
        };
        let mut acquired = self.at(scene, flags);
        if self.guard.is_some()
            && (prior | (acquired & !self.disclosures)) & self.required != self.required
        {
            acquired &= !self.disclosures;
        }
        prior | acquired
    }
    // Removing a discovery can end a fact's applicability, but it cannot
    // undo a reader's or character's earlier disclosure on this path.
    fn known(&self, state: u16) -> bool {
        state & self.required == self.required
            && (state & self.direct != 0
                || (self.linked != 0 && state & self.linked == self.linked))
    }
}

/// Only the explicit author comparison may enumerate unvisited claims.
pub(crate) fn route_report(
    root: &Path,
    book: &Book,
    traversal: Option<Traversal<'_>>,
    visited: &[String],
    viewpoint: Option<&Viewpoint>,
    compare: bool,
) -> Result<String> {
    evaluate(
        &resolved(root)?,
        book,
        traversal,
        visited,
        viewpoint,
        compare,
        None,
    )
}

pub(crate) fn scoped_facts(
    root: &Path,
    book: &Book,
    visited: &[String],
    viewpoint: &Viewpoint,
) -> Result<Vec<(String, Vec<String>)>> {
    if visited.is_empty() {
        return Ok(Vec::new());
    }
    Ok(
        indexed_facts(&resolved(root)?, book, visited, viewpoint, None)?
            .into_values()
            .collect(),
    )
}

fn resolved(root: &Path) -> Result<Value> {
    let mut data = load_notes_with_limit(root, 4 * 1024 * 1024)?;
    anyhow::ensure!(
        data["notes"].as_array().map_or(0, Vec::len) <= 4096,
        "Comparison incomplete. Too many notes to project knowledge."
    );
    entities::resolve(&mut data, None)?;
    Ok(data)
}

// The two projections share the same resolved notebook. Record positions
// distinguish separate notes with equal labels, including legacy notes without IDs.
type ScopedFacts = BTreeMap<(usize, bool), (String, Vec<String>)>;
pub(super) fn indexed_facts(
    data: &Value,
    book: &Book,
    visited: &[String],
    who: &Viewpoint,
    traversal: Option<Traversal<'_>>,
) -> Result<ScopedFacts> {
    let mut facts = BTreeMap::new();
    evaluate(
        data,
        book,
        traversal,
        visited,
        Some(who),
        false,
        Some((&mut facts, true)),
    )?;
    Ok(facts)
}

/// Compare positions only within one resolved notebook. A working passage
/// has not yet disclosed anything on its current arrival.
pub(crate) fn prefix_facts(
    root: &Path,
    reader: &Reader,
    first: &ReadingRoute,
    second: Option<&ReadingRoute>,
    viewpoint: &Viewpoint,
) -> Result<(ScopedFacts, Option<ScopedFacts>)> {
    let data = resolved(root)?;
    prefix_from_notebook(&data, reader, first, second, viewpoint)
}

pub(super) fn prefix_from_notebook(
    data: &Value,
    reader: &Reader,
    first: &ReadingRoute,
    second: Option<&ReadingRoute>,
    viewpoint: &Viewpoint,
) -> Result<(ScopedFacts, Option<ScopedFacts>)> {
    let n = data["notes"].as_array().map_or(0, Vec::len);
    let steps = first.len_steps() + second.map_or(0, ReadingRoute::len_steps);
    anyhow::ensure!(
        n <= 4096 && n.saturating_mul(steps) <= 2_000_000,
        "Too many notes or visits to project reader knowledge."
    );
    let project = |route: &ReadingRoute| -> Result<ScopedFacts> {
        if route.len_steps() == 0 {
            return Ok(BTreeMap::new());
        }
        let mut prefix = route.clone();
        prefix.back();
        let visited = prefix.visited().map(str::to_owned).collect::<Vec<_>>();
        let mut facts = BTreeMap::new();
        evaluate(
            data,
            reader.manuscript().0,
            Some((reader, &prefix)),
            &visited,
            Some(viewpoint),
            false,
            Some((&mut facts, false)),
        )?;
        Ok(facts)
    };
    Ok((project(first)?, second.map(project).transpose()?))
}

pub(crate) fn paired_facts(
    root: &Path,
    reader: &Reader,
    routes: [&ReadingRoute; 2],
    who: &Viewpoint,
) -> Result<[ScopedFacts; 2]> {
    let paths = routes.map(|r| r.visited().map(str::to_owned).collect::<Vec<_>>());
    let mut data = load_notes_with_limit(root, 4 * 1024 * 1024)?;
    let count = data["notes"].as_array().map_or(0, Vec::len);
    anyhow::ensure!(
        count <= 4096 && count.saturating_mul(paths[0].len() + paths[1].len()) <= 2_000_000,
        "Comparison incomplete. Too many notes for these paths."
    );
    entities::resolve(&mut data, None)?;
    Ok([
        indexed_facts(
            &data,
            reader.manuscript().0,
            &paths[0],
            who,
            Some((reader, routes[0])),
        )?,
        indexed_facts(
            &data,
            reader.manuscript().0,
            &paths[1],
            who,
            Some((reader, routes[1])),
        )?,
    ])
}

fn evaluate(
    data: &Value,
    book: &Book,
    traversal: Option<Traversal<'_>>,
    visited: &[String],
    viewpoint: Option<&Viewpoint>,
    compare: bool,
    mut facts: Option<(&mut ScopedFacts, bool)>,
) -> Result<String> {
    if let Some(Viewpoint::Character(name)) = viewpoint {
        anyhow::ensure!(!name.trim().is_empty(), "Enter a character name or @ID");
    }
    let first = visited.first().context("Empty reading route")?;
    let last = visited.last().context("Empty reading route")?;
    let count = data["notes"].as_array().map_or(0, Vec::len);
    anyhow::ensure!(
        count.saturating_mul(visited.len()) <= 2_000_000,
        "Comparison incomplete. Too many notes for this path."
    );
    let notes = array(data, "notes");
    let guarded = notes.iter().any(|n| n.get("route_condition").is_some());
    let scope = traversal.filter(|(reader, _)| guarded && reader.structure.is_some());
    let flags = scope
        .map(|(reader, route)| route.visit_flags(reader))
        .transpose()?;
    let mut sources_by_scene = scope.map(|(reader, _)| Sources::new(reader));
    let empty = BTreeSet::new();
    let paths = if compare {
        if let Some(graph) = traversal.and_then(|(r, _)| r.structure.as_ref()) {
            let mut needed = notes
                .iter()
                .filter_map(|n| n["route_condition"]["flag"].as_str().map(str::to_owned))
                .collect::<BTreeSet<_>>();
            if guarded {
                needed.extend(notes.iter().flat_map(|note| {
                    note["route_condition"]["additional"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|item| item["flag"].as_str().map(str::to_owned))
                }));
                needed.extend(graph.variants.values().map(|v| v.prose().flag.clone()));
            }
            Some(graph.paths(&book.scenes.iter().map(|s| s.id.clone()).collect(), &needed)?)
        } else {
            None
        }
    } else {
        None
    };
    let map = entities::entity_map(data)?;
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
    let mut budget = frequency::Budget::default();
    let mut report_bytes = 0usize;
    for (index, note) in notes.into_iter().enumerate() {
        if state(&note) != "approved" {
            continue;
        }
        let mut test = Conditions::default();
        if note.get("route_condition").is_some() {
            let (Some((reader, _)), Some(cache)) = (scope, &mut sources_by_scene) else {
                continue;
            };
            let Some(guard) = cache.bind(reader, &note) else {
                continue;
            };
            if guard.passage() && facts.as_ref().is_some_and(|(_, include)| !*include) {
                continue;
            }
            test.guard = Some(guard);
        }
        test.required = test.visibility(&note, true);
        test.guarded = test.required;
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
        if viewpoint.is_some() {
            test.guarded |= test.direct;
            test.disclosures |= test.direct;
        }
        if let Some(p) = profile {
            let reveal = test.event(linked.clone());
            test.guarded |= reveal;
            test.disclosures |= reveal;
            test.linked = test.visibility(p, false) | reveal;
        }
        let selected = if let (Some(gate), Some(arrivals)) = (&test.guard, &flags) {
            let mut revealed = BTreeSet::new();
            let mut bits = 0;
            for (scene, flags) in visited.iter().zip(arrivals) {
                bits = test.advance(bits, scene, flags);
                if gate.eligible(scene, flags) {
                    revealed.insert(scene);
                }
            }
            direct.retain(|s| revealed.contains(s));
            linked.retain(|s| revealed.contains(s));
            bits
        } else {
            route
                .iter()
                .filter_map(|s| test.events.get(*s))
                .fold(0, |a, b| a | b)
        };
        let known = test.known(selected);
        let historical = known
            && test.guard.as_ref().is_some_and(|gate| {
                !gate.active(flags.as_ref().and_then(|f| f.last()).unwrap_or(&empty))
            });
        let claim = || {
            if historical {
                format!(
                    "Earlier disclosure (condition no longer holds) · {}",
                    claim_text(&note)
                )
            } else {
                label(&note)
            }
        };
        if !known && !compare {
            continue;
        }
        if let Some((output, _)) = facts.as_mut() {
            let ids = sources(&note);
            if known && !ids.is_empty() && ids.iter().all(|id| unique.contains(id.as_str())) {
                output.insert((index, historical), (claim(), ids));
            }
            continue;
        }
        let (frequency, witness) = match &paths {
            Some(edges) => test.frequency(edges, last, &mut budget),
            None if compare => (if known { "Always" } else { "Never" }, String::new()),
            None => ("", String::new()),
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
        let mut line = format!("- {} · {detail}", claim());
        if compare {
            line.insert_str(2, &format!("{frequency} · "));
            if !witness.is_empty() {
                line.push_str("\n  ");
                line.push_str(&witness);
            }
            report_bytes += line.len() + 1;
            if report_bytes > 256 * 1024 {
                lines.push("Comparison incomplete. Report size limit reached.".into());
                break;
            }
        }
        lines.push(line);
    }
    if lines.len() == 1 {
        lines.push("- No sourced knowledge on this route.".to_owned());
    }
    Ok(lines.join("\n"))
}
