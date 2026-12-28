//! A route records decisions, never scene prose or notebook data.
use super::*;
use crate::structure::RouteState;
use serde::{Deserialize, Serialize};
use std::fs;
pub(super) mod review;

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
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadingRoute {
    entry: String,
    branching: bool,
    steps: Vec<Step>,
}

impl Reader {
    pub fn route(&self) -> Option<ReadingRoute> {
        Some(ReadingRoute {
            entry: self.entry()?.into(),
            branching: self.structure.is_some(),
            steps: Vec::new(),
        })
    }

    pub fn resume(root: &Path, name: &str) -> Result<(Self, ReadingRoute)> {
        Self::with_snapshot_lock(root, || {
            let route = Routes::read(root)?
                .routes
                .remove(name)
                .context("Reading route no longer exists")?;
            let reader = Self::read_snapshot(root)?;
            route.validate(&reader)?;
            Ok((reader, route))
        })
    }
}

impl ReadingRoute {
    pub fn names(root: &Path) -> Result<Vec<String>> {
        Ok(Routes::read(root)?.routes.into_keys().collect())
    }

    pub fn current(&self) -> &str {
        self.steps.last().map_or(&self.entry, |s| &s.to)
    }

    pub fn len_steps(&self) -> usize {
        self.steps.len()
    }

    pub fn follow(&mut self, choice: &Choice) {
        self.steps.push(Step {
            label: choice.label.clone(),
            to: choice.to.clone(),
        });
    }

    pub fn back(&mut self) {
        self.steps.pop();
    }

    pub(crate) fn validate(&self, reader: &Reader) -> Result<()> {
        self.replay(reader).map(|_| ())
    }

    pub(super) fn replay<'a>(&self, reader: &'a Reader) -> Result<RouteState<'a>> {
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
        let mut state = RouteState::default();
        if let Some(graph) = &reader.structure {
            state.enter(graph, from);
        }
        for (index, step) in self.steps.iter().enumerate() {
            let n = index + 1;
            let label = &step.label;
            ensure!(
                reader.prose.contains_key(&step.to),
                "Stale route at step {n} from ‘{from}’. Missing scene ‘{}’.",
                step.to
            );
            if let Some(graph) = &reader.structure {
                let link = graph.choices.get(from)
                    .and_then(|links| links.iter().find(|c| c.label == *label))
                    .with_context(|| {
                        format!("Stale route at step {n}. Choice ‘{label}’ from ‘{from}’ was removed or renamed.")
                    })?;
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
                state.follow(graph, link);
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
            self.validate(&Reader::read_snapshot(root)?)?;
            let mut data = Routes::read(root)?;
            ensure!(
                !data.routes.contains_key(name),
                "A route named ‘{name}’ already exists. Choose another name."
            );
            data.routes.insert(name.into(), self.clone());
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
                reader.structure.as_ref(),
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
