//! A route records decisions, never scene prose or notebook data.
use super::*;
use crate::{RouteEffect, structure::RouteState};
use serde::{Deserialize, Serialize};
use std::fs;
pub(super) mod convergence;
pub(super) mod model_reader;
pub(super) mod review;
pub(super) mod revisions;
use revisions::Revisions;
use std::sync::Arc;

/// Only actions available on the actual path, without conditions or private notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteAction<'a> {
    pub label: &'a str,
    pub to: &'a str,
}

/// One occurrence in reading order. Effects describe arrival, including entry
/// discoveries. The final visit has no chosen action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteVisit<'a> {
    pub scene: &'a str,
    pub offered: Vec<RouteAction<'a>>,
    pub chosen: Option<RouteAction<'a>>,
    pub effects: Vec<RouteEffect<'a>>,
}

const FILE: &str = ".qt/reading-routes.json";

#[derive(Serialize, Deserialize)]
struct Routes {
    schema: u32,
    routes: BTreeMap<String, ReadingRoute>,
}

impl Routes {
    fn read(root: &Path) -> Result<Self> {
        let path = root.join(FILE);
        crate::ensure_no_symlink_components(&path)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    schema: 1,
                    routes: BTreeMap::new(),
                });
            }
            meta => ensure!(meta?.is_file(), "Expected a regular file at {FILE}"),
        }
        let data: Self =
            serde_json::from_slice(&fs::read(path)?).context("Invalid reading routes")?;
        ensure!(
            data.schema == 1,
            "Unsupported reading routes version {}",
            data.schema
        );
        Ok(data)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Step {
    label: String,
    to: String,
}

/// The previous destination supplies the next source, even on repeated visits.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadingRoute {
    entry: String,
    branching: bool,
    steps: Vec<Step>,
    /// Entry, then one revision for each decision and its arrival.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule_revisions: Option<Vec<String>>,
    /// Only needed to append a step from this preview. Not checkpoint identity.
    #[serde(skip)]
    snapshot: Option<Arc<Revisions>>,
}

impl PartialEq for ReadingRoute {
    fn eq(&self, other: &Self) -> bool {
        self.entry == other.entry
            && self.branching == other.branching
            && self.steps == other.steps
            && self.rule_revisions == other.rule_revisions
    }
}
impl Eq for ReadingRoute {}

impl Reader {
    pub fn route(&self) -> Option<ReadingRoute> {
        Some(ReadingRoute {
            entry: self.entry()?.into(),
            branching: self.structure.is_some(),
            steps: Vec::new(),
            rule_revisions: self.revisions.as_ref().map(|r| vec![r.entry.clone()]),
            snapshot: self.revisions.clone(),
        })
    }

    pub fn resume(root: &Path, name: &str) -> Result<(Self, ReadingRoute)> {
        Self::with_snapshot_lock(root, || {
            let route = ReadingRoute::load_checkpoint(root, name)?;
            let reader = Self::read_snapshot(root)?;
            let route = route.bound(&reader)?;
            Ok((reader, route))
        })
    }
}

impl ReadingRoute {
    /// Load an author-saved route without opening a reader snapshot.  Callers
    /// that already hold the manuscript lock (for example publication) use
    /// this before an operation which performs its own current-snapshot
    /// validation.
    pub fn load_checkpoint(root: &Path, name: &str) -> Result<Self> {
        Routes::read(root)?
            .routes
            .get(name.trim())
            .cloned()
            .context("Reading route no longer exists")
    }

    pub fn names(root: &Path) -> Result<Vec<String>> {
        Ok(Routes::read(root)?.routes.into_keys().collect())
    }

    /// Selection is advisory. Replay and verify the chosen route at preview time.
    pub fn names_at(root: &Path, scene: &str) -> Result<Vec<String>> {
        Ok(Routes::read(root)?
            .routes
            .into_iter()
            .filter_map(|(name, r)| (r.is_branching() && r.current() == scene).then_some(name))
            .collect())
    }

    pub fn is_branching(&self) -> bool {
        self.branching
    }

    pub fn current(&self) -> &str {
        self.steps.last().map_or(&self.entry, |s| &s.to)
    }

    pub fn len_steps(&self) -> usize {
        self.steps.len()
    }

    // Upgrade legacy decisions in memory only after complete replay.
    fn bound(&self, reader: &Reader) -> Result<Self> {
        self.validate(reader)?;
        let mut route = reader.route().context("Missing entry")?;
        for step in &self.steps {
            route.record(step.clone());
        }
        Ok(route)
    }

    // A shared prefix identifies the same reader arrival. Keep the
    // evidence digest separate so edits remain visible for re-review.
    pub(crate) fn thread_anchors(&self, reader: &Reader) -> Result<Vec<super::threads::Anchor>> {
        use crate::writer_profile::digest;
        ensure!(
            self.len_steps() < 4096,
            "Thread tracking supports up to 4,096 visits."
        );
        let bound = self.bound(reader)?;
        let mut path = String::new();
        let mut source = String::new();
        let mut cache = BTreeMap::new();
        let mut anchors = Vec::new();
        for (i, (id, text)) in bound.visited().zip(bound.rendered(reader)?).enumerate() {
            let via = i.checked_sub(1).map(|n| bound.steps[n].label.as_str());
            path = digest(&serde_json::to_string(&(&path, id, via, bound.branching))?);
            let revision = bound.rule_revisions.as_ref().and_then(|pins| pins.get(i));
            let prose = cache
                .entry((text.as_ptr(), text.len()))
                .or_insert_with(|| digest(text));
            source = digest(&serde_json::to_string(&(&source, prose, revision))?);
            anchors.push(super::threads::Anchor {
                visit: i + 1,
                scene: id.to_owned(),
                path: path.clone(),
                source: source.clone(),
            });
        }
        Ok(anchors)
    }

    fn record(&mut self, step: Step) {
        let from = self.current();
        let revision = self
            .snapshot
            .as_ref()
            .and_then(|r| r.choice(from, &step.label))
            .cloned();
        if let Some(revisions) = &mut self.rule_revisions {
            // A detached checkpoint cannot authorize a new step. Resume first.
            revisions.push(revision.unwrap_or_default());
        }
        self.steps.push(step);
    }

    pub fn follow(&mut self, choice: &Choice) {
        self.record(Step {
            label: choice.label.clone(),
            to: choice.to.clone(),
        });
    }

    pub fn back(&mut self) {
        if self.steps.pop().is_some()
            && let Some(revisions) = &mut self.rule_revisions
        {
            revisions.pop();
        }
    }

    pub(crate) fn validate(&self, reader: &Reader) -> Result<()> {
        self.replay(reader).map(|_| ())
    }

    /// The reader's currently held items, derived from the validated route.
    /// Back and resume therefore use the same state as choice eligibility.
    pub fn inventory(&self, reader: &Reader) -> Result<BTreeMap<String, String>> {
        if reader
            .structure
            .as_ref()
            .is_none_or(|g| g.inventory_items.is_empty())
        {
            return Ok(BTreeMap::new());
        }
        let state = self.replay(reader)?;
        Ok(reader.inventory_from_state(&state))
    }

    /// Replay against the same saved snapshot as the preview. History is
    /// derived, never trusted from a checkpoint or sent to review providers.
    pub fn history<'a>(&'a self, reader: &'a Reader) -> Result<Vec<RouteVisit<'a>>> {
        ensure!(
            self.steps.len() < 4096,
            "Visit history is limited to 4,096 visits."
        );
        let mut visits = vec![];
        self.walk(reader, Some(&mut visits), None, None)?;
        Ok(visits)
    }

    pub(super) fn replay<'a>(&'a self, reader: &'a Reader) -> Result<RouteState<'a>> {
        self.walk(reader, None, None, None)
    }

    /// Resolve each occurrence independently. A loop can change the text of a scene.
    pub fn rendered<'a>(&'a self, reader: &'a Reader) -> Result<Vec<&'a str>> {
        let mut prose = Vec::new();
        self.walk(reader, None, Some(&mut prose), None)?;
        Ok(prose)
    }

    pub(crate) fn visit_flags<'a>(
        &'a self,
        reader: &'a Reader,
    ) -> Result<Vec<std::collections::BTreeSet<&'a str>>> {
        ensure!(
            self.steps.len() < 4096,
            "Conditional knowledge is limited to 4,096 visits."
        );
        let mut flags = Vec::new();
        self.walk(reader, None, None, Some(&mut flags))?;
        Ok(flags)
    }

    fn walk<'a>(
        &'a self,
        reader: &'a Reader,
        mut history: Option<&mut Vec<RouteVisit<'a>>>,
        mut prose: Option<&mut Vec<&'a str>>,
        mut flags: Option<&mut Vec<std::collections::BTreeSet<&'a str>>>,
    ) -> Result<RouteState<'a>> {
        ensure!(
            self.branching == reader.structure.is_some(),
            "Stale route. The book changed between linear and branching."
        );
        ensure!(
            reader.entry() == Some(&self.entry),
            "Stale route. The entry is no longer ‘{}’.",
            self.entry
        );
        let mut from = self.entry.as_str();
        ensure!(
            reader.prose.contains_key(from),
            "Stale route. Missing entry scene ‘{from}’."
        );
        if let Some(pins) = &self.rule_revisions {
            ensure!(
                self.branching && pins.len() == self.steps.len() + 1,
                "Incomplete route revisions. Review this checkpoint."
            );
            ensure!(
                reader
                    .revisions
                    .as_ref()
                    .is_some_and(|r| pins[0] == r.entry),
                "Stale route at visit 1. Entry discoveries changed. Review this checkpoint."
            );
        }
        let mut state = RouteState::default();
        let mut effects = Vec::new();
        let mut remaining = 100_000usize;
        if let Some(graph) = &reader.structure {
            state.enter_recording(graph, from, |event| {
                if history.is_some() {
                    effects.push(event);
                }
            });
        }
        for index in 0..=self.steps.len() {
            let n = index + 1;
            let step = self.steps.get(index);
            if let Some(arrivals) = flags.as_deref_mut() {
                remaining = remaining
                    .checked_sub(state.flags.len())
                    .context("Too many discoveries for conditional knowledge.")?;
                arrivals.push(state.flags.clone());
            }
            if let Some(texts) = prose.as_deref_mut() {
                texts.push(reader.render_visit(from, &state)?);
            }
            if let Some(visits) = history.as_deref_mut() {
                let mut offered = Vec::new();
                remaining = remaining
                    .checked_sub(effects.len())
                    .context("Too many changes for visit history.")?;
                if let Some(graph) = &reader.structure {
                    if let Some(choices) = graph.choices.get(from) {
                        remaining = remaining
                            .checked_sub(choices.len())
                            .context("Too many choices for visit history.")?;
                        offered.extend(choices.iter().filter(|c| state.allows(c)).map(|c| {
                            RouteAction {
                                label: &c.label,
                                to: &c.to,
                            }
                        }));
                    }
                } else if let Some(next) = reader.book.scenes.get(n) {
                    offered.push(RouteAction {
                        label: "Continue",
                        to: &next.id,
                    });
                }
                visits.push(RouteVisit {
                    scene: from,
                    offered,
                    chosen: step.map(|s| RouteAction {
                        label: &s.label,
                        to: &s.to,
                    }),
                    effects: std::mem::take(&mut effects),
                });
            }
            let Some(step) = step else { break };
            let label = &step.label;
            ensure!(
                reader.prose.contains_key(&step.to),
                "Stale route at step {n} from ‘{from}’. Missing scene ‘{}’.",
                step.to
            );
            if let Some(graph) = &reader.structure {
                let mut matches = graph
                    .choices
                    .get(from)
                    .into_iter()
                    .flatten()
                    .filter(|c| c.label == *label);
                let link = matches.next()
                    .with_context(|| {
                        format!("Stale route at step {n}. Choice ‘{label}’ from ‘{from}’ was removed or renamed.")
                    })?;
                ensure!(
                    matches.next().is_none(),
                    "Ambiguous choice at step {n} from ‘{from}’. Review the route."
                );
                ensure!(
                    link.to == step.to,
                    "Stale route at step {n}. Choice ‘{label}’ from ‘{from}’ now leads to ‘{}’ instead of ‘{}’.",
                    link.to,
                    step.to
                );
                ensure!(
                    state.allows(link),
                    "Stale route at step {n}. Choice ‘{label}’ from ‘{from}’ no longer meets its requirements."
                );
                if let Some(pins) = &self.rule_revisions {
                    ensure!(
                        reader
                            .revisions
                            .as_ref()
                            .and_then(|r| r.choice(from, label))
                            == Some(&pins[n]),
                        "Stale route at visit {n}. Choice ‘{label}’ or its arrival discoveries changed. Review this checkpoint."
                    );
                }
                // Counter rules postdate unversioned checkpoints. Never infer
                // an acquisition or spend the original reader did not make.
                ensure!(
                    self.rule_revisions.is_some() || link.rules.counter.is_none(),
                    "Legacy route at step {n} cannot verify the counter on ‘{label}’. Restart preview and choose this path again."
                );
                state.follow_recording(graph, link, |event| {
                    if history.is_some() {
                        effects.push(event);
                    }
                });
            } else {
                ensure!(
                    label == "Continue"
                        && reader
                            .book
                            .scenes
                            .get(n)
                            .is_some_and(|scene| scene.id == step.to),
                    "Stale route at step {n}. ‘{}’ no longer follows ‘{from}’ in manuscript order.",
                    step.to
                );
            }
            from = &step.to;
        }
        Ok(state)
    }

    /// Scene ids visited by this route, including its entry and current scene.
    pub fn visited(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.entry.as_str()).chain(self.steps.iter().map(|step| step.to.as_str()))
    }

    pub fn save(&self, root: &Path, name: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && !name.contains(char::is_control),
            "Give this route a single-line name."
        );
        crate::with_book_lock(root, |root| {
            let checkpoint = self.bound(&Reader::read_snapshot(root)?)?;
            let mut data = Routes::read(root)?;
            ensure!(
                !data.routes.contains_key(name),
                "A route named ‘{name}’ already exists. Choose another name."
            );
            data.routes.insert(name.into(), checkpoint);
            crate::book::atomic_write(&root.join(FILE), &serde_json::to_vec_pretty(&data)?)
        })
    }

    pub fn knowledge(&self, root: &Path, character: &str) -> Result<String> {
        self.viewpoint(root, &crate::Viewpoint::Character(character.into()))
    }

    pub fn viewpoint(&self, root: &Path, who: &crate::Viewpoint) -> Result<String> {
        self.report(root, Some(who), false)
    }

    /// Recheck the displayed scope immediately before sending. Author reports,
    /// comparisons and previous answers cannot be appended to this request.
    pub fn assistant_prompt(
        &self,
        root: &Path,
        who: &crate::Viewpoint,
        shown: &str,
        question: &str,
    ) -> Result<String> {
        let question = question.trim();
        ensure!(!question.is_empty(), "Enter a question.");
        let evidence = self.viewpoint(root, who)?;
        ensure!(
            shown == evidence,
            "The notebook changed. Reopen the viewpoint before asking."
        );
        let prompt = serde_json::to_string(
            &serde_json::json!({"viewpoint_report":evidence,"question":question}),
        )?;
        ensure!(
            prompt.len() <= 65536,
            "This report and question exceed 64 KiB. Choose a narrower viewpoint."
        );
        Ok(prompt)
    }

    /// Build the isolated, read-only continuity-review context from the exact
    /// viewpoint the reader is currently shown. Route state is deliberately
    /// reduced to visited scene ids: the model receives no choices, graph
    /// state, author report, comparison, or prior conversation.
    pub fn continuity_review_prompt(
        &self,
        root: &Path,
        who: &crate::Viewpoint,
        shown: &str,
    ) -> Result<String> {
        let evidence = self.viewpoint(root, who)?;
        ensure!(
            shown == evidence,
            "The notebook changed. Reopen the viewpoint before reviewing continuity."
        );
        let prompt = serde_json::to_string(&serde_json::json!({
            "viewpoint_report": evidence,
            "visited_scene_ids": self.visited().collect::<Vec<_>>(),
            "task": "Review one sourced claim from viewpoint_report. For scene, cite only an ID from the [evidence: ...] marker on the same line as the quote. visited_scene_ids gives route order only. A visit alone is never evidence. Give read-only advice."
        }))?;
        ensure!(
            prompt.len() <= 65536,
            "This viewpoint review exceeds 64 KiB. Choose a narrower viewpoint."
        );
        Ok(prompt)
    }

    pub fn author_report(&self, root: &Path) -> Result<String> {
        self.report(root, None, false)
    }

    pub fn compare(&self, root: &Path, who: &crate::Viewpoint) -> Result<String> {
        self.report(root, Some(who), true)
    }

    fn report(&self, root: &Path, who: Option<&crate::Viewpoint>, compare: bool) -> Result<String> {
        Reader::with_snapshot_lock(root, || {
            let reader = Reader::read_snapshot(root)?;
            let state = self.replay(&reader)?;
            let visited = self.visited().map(str::to_owned).collect::<Vec<_>>();
            let mut report = crate::story::route_report(
                root,
                &reader.book,
                Some((&reader, self)),
                &visited,
                who,
                compare,
            )?;
            if who.is_none() {
                let summary = state.summary();
                if !summary.is_empty() {
                    report.push_str(&format!("\n\nCurrent route state\n{summary}"));
                }
            }
            Ok(report)
        })
    }
}

#[cfg(test)]
mod tests;
