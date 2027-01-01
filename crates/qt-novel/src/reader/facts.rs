//! Route-conditioned notebook facts are approved from one concrete arrival.
//! The ticket retains every input that can make that arrival misleading, so a
//! later notebook, manuscript, or graph edit cannot be committed silently.
use super::*;
use crate::{
    StoryEntry,
    structure::{StoryStructure, validate_identifier},
    writer_profile::digest,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const NOTES_PATH: &str = "story/notes.json";
const MAX_NOTEBOOK_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteFact {
    pub flag: String,
    pub absent: bool,
    pub subject: String,
    pub claim: String,
    pub reader: bool,
    pub known_by: String,
}

/// A named reveal applies when the route reaches that scene with the
/// required evidence. An omitted destination means the source visit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactReveals {
    pub reader: Option<String>,
    pub characters: Option<String>,
}

/// An additional discovery state required for a route-conditioned fact.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryRequirement {
    pub flag: String,
    pub absent: bool,
}

/// Opaque review of a single rendered arrival and its intended audience.
#[derive(Debug, PartialEq, Eq)]
pub struct FactPreview {
    root: PathBuf,
    manuscript_revision: String,
    route: ReadingRoute,
    fact: RouteFact,
    reveals: FactReveals,
    additional: Vec<DiscoveryRequirement>,
    passage: bool,
    notebook_revision: String,
    summary: String,
}

impl FactPreview {
    pub fn summary(&self) -> &str {
        &self.summary
    }
}

impl Reader {
    pub fn preview_fact(
        &self,
        root: &Path,
        route: &ReadingRoute,
        fact: RouteFact,
    ) -> Result<FactPreview> {
        self.preview_fact_with_reveals(root, route, fact, FactReveals::default())
    }

    pub fn preview_fact_with_reveals(
        &self,
        root: &Path,
        route: &ReadingRoute,
        fact: RouteFact,
        reveals: FactReveals,
    ) -> Result<FactPreview> {
        self.preview_fact_with_conditions(root, route, fact, reveals, Vec::new())
    }

    pub fn preview_fact_with_conditions(
        &self,
        root: &Path,
        route: &ReadingRoute,
        fact: RouteFact,
        reveals: FactReveals,
        additional: Vec<DiscoveryRequirement>,
    ) -> Result<FactPreview> {
        Self::with_snapshot_lock(root, || {
            let fresh = Self::read_snapshot(root)?;
            ensure_snapshot(self, &fresh)?;
            fresh
                .fact_preview(root, route, fact, reveals, additional, false)
                .map(|(ticket, _)| ticket)
        })
    }

    /// A local observation is disclosed only during this rendered passage.
    /// It cannot have a delayed reveal for any audience.
    pub fn preview_passage_fact(
        &self,
        root: &Path,
        route: &ReadingRoute,
        fact: RouteFact,
        additional: Vec<DiscoveryRequirement>,
    ) -> Result<FactPreview> {
        Self::with_snapshot_lock(root, || {
            let fresh = Self::read_snapshot(root)?;
            ensure_snapshot(self, &fresh)?;
            fresh
                .fact_preview(root, route, fact, FactReveals::default(), additional, true)
                .map(|(ticket, _)| ticket)
        })
    }

    pub fn approve_fact(&self, root: &Path, preview: &FactPreview) -> Result<()> {
        ensure!(
            preview.root == root,
            "This preview belongs to a different project."
        );
        crate::with_book_lock(root, |root| {
            let fresh = Self::read_snapshot(root)?;
            ensure_snapshot(self, &fresh)?;
            let (current, after) = fresh.fact_preview(
                root,
                &preview.route,
                preview.fact.clone(),
                preview.reveals.clone(),
                preview.additional.clone(),
                preview.passage,
            )?;
            ensure!(
                current == *preview && digest(&read_notebook(root)?) == preview.notebook_revision,
                "The manuscript, route, or notebook changed. Reopen the fact preview."
            );
            crate::book::atomic_write(&root.join(NOTES_PATH), after.as_bytes())
        })
    }

    fn fact_preview(
        &self,
        root: &Path,
        route: &ReadingRoute,
        mut fact: RouteFact,
        reveals: FactReveals,
        mut additional: Vec<DiscoveryRequirement>,
        passage: bool,
    ) -> Result<(FactPreview, String)> {
        ensure!(
            !passage || (reveals.reader.is_none() && reveals.characters.is_none()),
            "Passage-local facts cannot have delayed reveals."
        );
        fact.flag = fact.flag.trim().into();
        fact.claim = fact.claim.trim().into();
        fact.subject = fact.subject.trim().into();
        fact.known_by = fact
            .known_by
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        validate_fact(&fact, self.structure.as_ref())?;
        ensure!(
            additional.len() <= 3,
            "Choose at most three additional discoveries."
        );
        let mut seen = std::collections::BTreeSet::from([fact.flag.clone()]);
        for requirement in &mut additional {
            requirement.flag = requirement.flag.trim().into();
            validate_identifier(&requirement.flag, "discovery")?;
            ensure!(
                seen.insert(requirement.flag.clone()),
                "Discovery requirements must be distinct."
            );
            ensure!(
                declared(
                    self.structure
                        .as_ref()
                        .context("Choose a branching manuscript.")?,
                    &requirement.flag
                ),
                "Discovery `{}` is not declared by the graph.",
                requirement.flag
            );
        }
        ensure!(
            (fact.reader || reveals.reader.is_none())
                && (!fact.known_by.is_empty() || reveals.characters.is_none()),
            "Choose an audience for each reveal."
        );
        for scene in [&reveals.reader, &reveals.characters].into_iter().flatten() {
            ensure!(
                self.prose.contains_key(scene),
                "Reveal scene unavailable. Choose another scene."
            );
        }
        let state = route.replay(self)?;
        ensure!(
            state.flags.contains(fact.flag.as_str()) != fact.absent,
            "This route does not currently have the required discovery state."
        );
        ensure!(
            additional
                .iter()
                .all(|r| state.flags.contains(r.flag.as_str()) != r.absent),
            "This route does not currently have every required discovery state."
        );
        let rendered = self.render_visit(route.current(), &state)?;
        let notebook = read_notebook(root)?;
        let alternate = self
            .variant(route.current())
            .is_some_and(|v| state.flags.contains(v.flag.as_str()));
        let after = conditioned_entry(
            &notebook,
            &fact,
            &reveals,
            &additional,
            route,
            (rendered, alternate),
            passage,
        )?;
        ensure!(
            after.len() <= MAX_NOTEBOOK_BYTES as usize,
            "This change would exceed the 4 MiB story notebook limit."
        );
        let condition = if fact.absent { "absent" } else { "present" };
        let mut audience = Vec::new();
        if fact.reader {
            audience.push(format!(
                "Reader · {}",
                reveals.reader.as_deref().unwrap_or(route.current())
            ));
        }
        if !fact.known_by.is_empty() {
            audience.push(format!(
                "{} · {}",
                fact.known_by,
                reveals.characters.as_deref().unwrap_or(route.current())
            ));
        }
        let audience = audience.join("\n");
        let extra = additional
            .iter()
            .map(|r| {
                format!(
                    "\n{} {}",
                    r.flag,
                    if r.absent { "absent" } else { "present" }
                )
            })
            .collect::<String>();
        let prose = self
            .prose
            .iter()
            .map(|(id, body)| (id, digest(body)))
            .collect::<Vec<_>>();
        Ok((
            FactPreview {
                root: root.to_owned(),
                manuscript_revision: digest(&serde_json::to_string(&(
                    &self.book,
                    &self.structure,
                    prose,
                ))?),
                route: route.clone(),
                summary: format!(
                    "{} · {}\n{} {}{} · {}\n{}\n{}",
                    fact.subject,
                    fact.claim,
                    fact.flag,
                    condition,
                    extra,
                    route.current(),
                    if passage {
                        if alternate {
                            "Only in this passage · alternate rendering · cleared on departure"
                        } else {
                            "Only in this passage · original rendering · cleared on departure"
                        }
                    } else {
                        "Reveal when reached with this evidence"
                    },
                    audience
                ),
                fact,
                reveals,
                additional,
                passage,
                notebook_revision: digest(&notebook),
            },
            after,
        ))
    }
}

fn validate_fact(fact: &RouteFact, graph: Option<&StoryStructure>) -> Result<()> {
    validate_identifier(fact.flag.trim(), "discovery")?;
    ensure!(!fact.claim.is_empty(), "Enter a claim");
    ensure!(!fact.subject.is_empty(), "Enter a subject.");
    ensure!(
        fact.subject.len() <= 256 && fact.claim.len() <= 4096 && fact.known_by.len() <= 1024,
        "Use a shorter subject, claim or character list."
    );
    ensure!(
        [&fact.subject, &fact.claim, &fact.known_by]
            .iter()
            .all(|s| !s.chars().any(char::is_control)),
        "Use a single line for each fact field."
    );
    ensure!(
        fact.reader || !fact.known_by.trim().is_empty(),
        "Choose reader or a character"
    );
    let graph = graph.context("Choose a branching manuscript.")?;
    let is_declared = declared(graph, fact.flag.trim());
    ensure!(
        is_declared,
        "Discovery `{}` is not declared by the graph.",
        fact.flag.trim()
    );
    Ok(())
}

fn declared(graph: &StoryStructure, flag: &str) -> bool {
    graph.discoveries.values().flatten().any(|id| id == flag)
        || graph
            .choices
            .values()
            .flatten()
            .any(|choice| choice.rules.grant.contains(flag))
}

fn conditioned_entry(
    notebook: &str,
    fact: &RouteFact,
    reveals: &FactReveals,
    additional: &[DiscoveryRequirement],
    route: &ReadingRoute,
    rendering: (&str, bool),
    passage: bool,
) -> Result<String> {
    let (rendered, alternate) = rendering;
    let entry = StoryEntry::Record {
        kind: "fact".into(),
        subject: fact.subject.trim().into(),
        attribute: String::new(),
        claim: fact.claim.trim().into(),
        known_by: fact.known_by.trim().into(),
        quote: String::new(),
        state: "approved".into(),
    };
    let mut data: Value = serde_json::from_str(&entry.append(notebook, route.current())?)?;
    let note = data
        .get_mut("notes")
        .and_then(Value::as_array_mut)
        .and_then(|notes| notes.last_mut())
        .context("Missing approved route fact")?;
    let object = note
        .as_object_mut()
        .context("Invalid approved route fact")?;
    if fact.reader {
        object.insert(
            "reader_at".into(),
            json!([reveals.reader.as_deref().unwrap_or(route.current())]),
        );
    }
    if let Some(scene) = &reveals.characters {
        for holder in object
            .get_mut("known_by")
            .and_then(Value::as_array_mut)
            .context("Missing character disclosures")?
        {
            holder["scene"] = json!(scene);
        }
    }
    object.insert(
        "route_condition".into(),
        json!({
            "flag": fact.flag.trim(),
            "absent": fact.absent,
            "scene": route.current(),
            "revision": digest(rendered),
            "alternate": alternate,
        }),
    );
    if !additional.is_empty() {
        object["route_condition"]["additional"] = serde_json::to_value(additional)?;
    }
    if passage {
        object["route_condition"]["scope"] = json!("passage");
    }
    Ok(serde_json::to_string_pretty(&data)?)
}

pub(super) fn read_notebook(root: &Path) -> Result<String> {
    let path = root.join(NOTES_PATH);
    crate::book::ensure_no_symlink_components(&path)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(crate::starter_notes());
        }
        Err(error) => return Err(error.into()),
    };
    ensure!(metadata.is_file(), "Expected a regular story notebook");
    ensure!(
        metadata.len() <= MAX_NOTEBOOK_BYTES,
        "Comparison incomplete. Story notebook exceeds 4 MiB."
    );
    let data = fs::read_to_string(&path)?;
    ensure!(
        serde_json::from_str::<Value>(&data)?.is_object(),
        "Expected a story notebook object"
    );
    Ok(data)
}

fn ensure_snapshot(expected: &Reader, actual: &Reader) -> Result<()> {
    ensure!(
        expected.book == actual.book
            && expected.prose == actual.prose
            && expected.structure == actual.structure,
        "Manuscript changed. Restart preview and review the route fact again."
    );
    Ok(())
}
