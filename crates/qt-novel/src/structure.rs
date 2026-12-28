//! Optional branching-story structure stored separately from the manuscript order.
//!
//! A book remains linear until one of the editing operations creates
//! `story/structure.json`. Scene ids, rather than positions, are the graph keys so moving
//! scenes in `novel.json` does not alter routes.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Book,
    book::{atomic_write, sync_directory},
    ensure_no_symlink_components,
};

mod paths;
mod rules;
pub(crate) use paths::PathNode;
pub use rules::ChoiceRules;
pub(crate) use rules::RouteState;

const STRUCTURE_PATH: &str = "story/structure.json";
const SCHEMA: u32 = 1;

/// A named transition from one scene to another.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub to: String,
    /// Flags which must have been discovered before this transition is available.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requires: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "ChoiceRules::is_empty")]
    pub rules: ChoiceRules,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// The optional interactive structure of a manuscript.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoryStructure {
    #[serde(default = "schema")]
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Vec<Choice>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub endings: BTreeSet<String>,
    /// Flags revealed when a scene is visited.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub discoveries: BTreeMap<String, BTreeSet<String>>,
    /// Fields from a newer editor are retained when this editor changes a route.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for StoryStructure {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            entry: None,
            choices: BTreeMap::new(),
            endings: BTreeSet::new(),
            discoveries: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl StoryStructure {
    /// Loads the graph without treating its absence as an error for linear books.
    pub fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(STRUCTURE_PATH);
        ensure_no_symlink_components(&path)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("inspecting {}", path.display()));
            }
        };
        if metadata.file_type().is_symlink() {
            bail!("refusing symlinked story structure {}", path.display());
        }
        ensure!(
            metadata.is_file(),
            "{} must be a regular file",
            path.display()
        );
        let value: Self = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("parsing {}", path.display()))?;
        value.validate()?;
        Ok(Some(value))
    }

    /// Atomically persists the graph. An empty graph is removed, restoring a linear book.
    pub fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        let path = root.join(STRUCTURE_PATH);
        ensure_no_symlink_components(&path)?;
        if self.is_empty() {
            match fs::remove_file(&path) {
                Ok(()) => sync_directory(path.parent().expect("structure path has parent"))?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("removing {}", path.display()));
                }
            }
            return Ok(());
        }
        atomic_write(&path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn set_entry(&mut self, scene: impl Into<String>) {
        self.entry = Some(scene.into());
    }

    /// Adds one choice. Labels are unique for a source scene, allowing reliable removal.
    pub fn add_choice(
        &mut self,
        source: impl Into<String>,
        label: impl Into<String>,
        target: impl Into<String>,
    ) -> Result<()> {
        let source = source.into();
        let label = label.into().trim().to_owned();
        let target = target.into();
        validate_identifier(&source, "choice source")?;
        ensure!(!label.is_empty(), "choice name cannot be empty");
        validate_identifier(&target, "choice target")?;
        ensure!(
            !self.endings.contains(&source),
            "scene `{source}` is an ending; unmark it before adding a choice"
        );
        let choices = self.choices.entry(source.clone()).or_default();
        ensure!(
            !choices.iter().any(|choice| choice.label == label),
            "scene `{source}` already has a choice named `{label}`"
        );
        choices.push(Choice {
            label,
            to: target,
            requires: BTreeSet::new(),
            rules: Default::default(),
            extra: BTreeMap::new(),
        });
        Ok(())
    }

    /// Removes a named choice and returns an error when the choice was not present.
    pub fn remove_choice(&mut self, source: &str, label: &str) -> Result<Choice> {
        let choices = self
            .choices
            .get_mut(source)
            .with_context(|| format!("scene `{source}` has no choices"))?;
        let index = choices
            .iter()
            .position(|choice| choice.label == label)
            .with_context(|| format!("scene `{source}` has no choice named `{label}`"))?;
        let removed = choices.remove(index);
        if choices.is_empty() {
            self.choices.remove(source);
        }
        Ok(removed)
    }

    /// Replaces a choice's visible fields only when its previous value still matches.
    ///
    /// The comparison makes concurrent editor changes visible to callers, while mutating the
    /// existing choice retains fields introduced by newer editors and keeps route order intact.
    pub fn edit_choice(
        &mut self,
        source: &str,
        expected: &Choice,
        label: &str,
        to: &str,
    ) -> Result<()> {
        let label = label.trim();
        let to = to.trim();
        validate_identifier(source, "choice source")?;
        ensure!(!label.is_empty(), "choice name cannot be empty");
        validate_identifier(to, "choice target")?;

        let choices = self
            .choices
            .get_mut(source)
            .with_context(|| format!("scene `{source}` has no choices"))?;
        let index = choices
            .iter()
            .position(|choice| choice == expected)
            .with_context(|| {
                format!("choice from `{source}` was changed; refresh and try again")
            })?;
        ensure!(
            !choices
                .iter()
                .enumerate()
                .any(|(other, choice)| other != index && choice.label == label),
            "scene `{source}` already has a choice named `{label}`"
        );

        let choice = &mut choices[index];
        choice.label = label.to_owned();
        choice.to = to.to_owned();
        Ok(())
    }

    /// Toggles whether a scene is an intentional ending, returning its new state.
    pub fn toggle_ending(&mut self, scene: impl Into<String>) -> Result<bool> {
        let scene = scene.into();
        validate_identifier(&scene, "ending scene")?;
        if self.endings.remove(&scene) {
            Ok(false)
        } else {
            ensure!(
                self.choices.get(&scene).is_none_or(Vec::is_empty),
                "scene `{scene}` has choices; remove them before marking it as an ending"
            );
            self.endings.insert(scene);
            Ok(true)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entry.is_none()
            && self.choices.is_empty()
            && self.endings.is_empty()
            && self.discoveries.is_empty()
            && self.extra.is_empty()
    }

    /// A text report suitable for the editor report view. Cycles are listed as ordinary
    /// choices: revisiting scenes is a deliberate story device, not a diagnostic.
    pub fn report(&self, book: &Book) -> String {
        let scenes = book
            .scenes
            .iter()
            .map(|scene| (scene.id.as_str(), scene.title.as_str()))
            .collect::<BTreeMap<_, _>>();
        let name = |id: &str| match scenes.get(id).copied() {
            Some("") => id.to_owned(),
            Some(title) => format!("{id} · {title}"),
            None => format!("{id} · missing scene"),
        };
        let mut lines = vec![format!("Story graph — {}", book.title), "".into()];
        match &self.entry {
            Some(entry) => lines.push(format!("Entry: {}", name(entry))),
            None => lines.push("Entry: not set".into()),
        }
        lines.push("\nRoutes".into());
        if self.choices.is_empty() {
            lines.push("No choices have been added.".into());
        } else {
            for (source, choices) in &self.choices {
                lines.push(name(source));
                for choice in choices {
                    let requirements = choice.description();
                    lines.push(format!(
                        "  {} → {}{requirements}",
                        choice.label,
                        name(&choice.to)
                    ));
                }
            }
        }
        if !self.endings.is_empty() {
            lines.push("\nEndings".into());
            lines.extend(
                self.endings
                    .iter()
                    .map(|ending| format!("- {}", name(ending))),
            );
        }

        if !self.discoveries.is_empty() {
            lines.push("\nDiscoveries".into());
            for (scene, flags) in &self.discoveries {
                lines.push(format!(
                    "{} · {}",
                    name(scene),
                    flags.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
        }
        let diagnostics = self.diagnostics(book);
        lines.push("\nDiagnostics".into());
        if diagnostics.is_empty() {
            lines.push(
                "No missing targets, unreachable scenes, or dead ends. Cycles are allowed.".into(),
            );
        } else {
            lines.extend(diagnostics.into_iter().map(|item| format!("- {item}")));
            lines.push("Cycles are allowed.".into());
        }
        format!("{}\n", lines.join("\n"))
    }

    pub fn diagnostics(&self, book: &Book) -> Vec<String> {
        self.diagnostic_items(book)
            .into_iter()
            .map(|item| item.text)
            .collect()
    }

    /// Returns short diagnostics associated with their scene cards. The empty key holds
    /// graph-wide diagnostics and problems that cannot belong to a present scene card.
    pub fn diagnostics_by_scene(&self, book: &Book) -> BTreeMap<String, Vec<String>> {
        let mut diagnostics = BTreeMap::new();
        for item in self.diagnostic_items(book) {
            diagnostics
                .entry(item.scene.unwrap_or_default())
                .or_insert_with(Vec::new)
                .push(item.card_text);
        }
        diagnostics
    }

    fn diagnostic_items(&self, book: &Book) -> Vec<Diagnostic> {
        let ids = book
            .scenes
            .iter()
            .map(|scene| scene.id.clone())
            .collect::<BTreeSet<_>>();
        let mut diagnostics = Vec::new();
        if self.entry.is_none() {
            diagnostics.push(Diagnostic::global("No entry scene is set."));
        }
        if let Some(entry) = &self.entry
            && !ids.contains(entry)
        {
            diagnostics.push(Diagnostic::global(format!(
                "Entry scene `{entry}` is missing."
            )));
        }
        let mut declared = self
            .choices
            .iter()
            .filter(|(source, _)| ids.contains(*source))
            .flat_map(|(_, choices)| choices)
            .filter(|c| ids.contains(&c.to))
            .flat_map(|c| &c.rules.grant)
            .collect::<BTreeSet<_>>();
        for (scene, flags) in &self.discoveries {
            if ids.contains(scene) {
                declared.extend(flags.iter());
            } else {
                diagnostics.push(Diagnostic::global(format!(
                    "Discoveries refer to missing scene `{scene}`."
                )));
            }
        }
        for (source, choices) in &self.choices {
            let source_exists = ids.contains(source);
            if self.endings.contains(source) && !choices.is_empty() {
                let text = format!(
                    "Ending `{source}` has outgoing choices. Unmark the ending or remove its choices."
                );
                if source_exists {
                    diagnostics.push(Diagnostic::for_scene(
                        source,
                        text,
                        "Ending has outgoing choices.",
                    ));
                } else {
                    diagnostics.push(Diagnostic::global(text));
                }
            }
            if !source_exists {
                diagnostics.push(Diagnostic::global(format!(
                    "Choice source `{source}` is missing."
                )));
            }
            for choice in choices {
                for flag in choice.requires.iter().filter(|id| !declared.contains(*id)) {
                    diagnostics.push(Diagnostic::for_scene(
                        source,
                        format!(
                            "Choice `{}` from `{source}` requires `{flag}`, which no scene or choice grants.",
                            choice.label
                        ),
                        format!("Missing discovery: {flag}"),
                    ));
                }
                if !ids.contains(&choice.to) {
                    diagnostics.push(Diagnostic::global(format!(
                        "Choice `{}` from `{source}` targets missing scene `{}`.",
                        choice.label, choice.to
                    )));
                }
            }
        }
        for ending in &self.endings {
            if !ids.contains(ending) {
                diagnostics.push(Diagnostic::global(format!(
                    "Ending scene `{ending}` is missing."
                )));
            }
        }

        let reachable = self.reachable(&ids);
        if self.entry.is_some() {
            for scene in &book.scenes {
                if !reachable.contains(&scene.id) {
                    diagnostics.push(Diagnostic::for_scene(
                        &scene.id,
                        format!("Scene `{}` is unreachable from the entry.", scene.id),
                        "Unreachable from the entry.",
                    ));
                }
            }
        }
        for scene in &book.scenes {
            if self.entry.is_some() && !reachable.contains(&scene.id) {
                continue;
            }
            if !self.endings.contains(&scene.id)
                && self.choices.get(&scene.id).is_none_or(Vec::is_empty)
            {
                diagnostics.push(Diagnostic::for_scene(
                    &scene.id,
                    format!(
                        "Scene `{}` is a dead end (mark it as an ending or add a choice).",
                        scene.id
                    ),
                    "Dead end: mark as an ending or add a choice.",
                ));
            }
        }
        self.blocked_routes(&ids, &reachable, &mut diagnostics);
        diagnostics
    }

    fn reachable(&self, ids: &BTreeSet<String>) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let Some(entry) = self.entry.as_ref().filter(|entry| ids.contains(*entry)) else {
            return found;
        };
        let mut pending = VecDeque::from([entry.clone()]);
        while let Some(scene) = pending.pop_front() {
            if !found.insert(scene.clone()) {
                continue;
            }
            if let Some(choices) = self.choices.get(&scene) {
                for choice in choices {
                    if ids.contains(&choice.to) {
                        pending.push_back(choice.to.clone());
                    }
                }
            }
        }
        found
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == SCHEMA,
            "unsupported story structure schema {}",
            self.schema
        );
        if let Some(entry) = &self.entry {
            validate_identifier(entry, "entry scene")?;
        }
        for (source, choices) in &self.choices {
            validate_identifier(source, "choice source")?;
            let mut labels = BTreeSet::new();
            for choice in choices {
                ensure!(
                    !choice.label.trim().is_empty(),
                    "choice name cannot be empty"
                );
                validate_identifier(&choice.to, "choice target")?;
                choice.rules.validate(&choice.requires).with_context(|| {
                    format!("Invalid rules on choice ‘{}’ from ‘{source}’", choice.label)
                })?;
                for requirement in &choice.requires {
                    validate_identifier(requirement, "choice requirement")?;
                }
                ensure!(
                    labels.insert(&choice.label),
                    "duplicate choice `{}` from `{source}`",
                    choice.label
                );
            }
        }
        for ending in &self.endings {
            validate_identifier(ending, "ending scene")?;
        }
        for (scene, flags) in &self.discoveries {
            validate_identifier(scene, "discovery scene")?;
            for flag in flags {
                validate_identifier(flag, "discovery flag")?;
            }
        }
        Ok(())
    }
}

fn validate_identifier(identifier: &str, kind: &str) -> Result<()> {
    ensure!(
        !identifier.is_empty()
            && identifier.len() <= 128
            && identifier
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
        "invalid {kind} identifier: {identifier:?}"
    );
    Ok(())
}

struct Diagnostic {
    scene: Option<String>,
    text: String,
    card_text: String,
}

impl Diagnostic {
    fn global(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            scene: None,
            card_text: text.clone(),
            text,
        }
    }

    fn for_scene(scene: &str, text: impl Into<String>, card_text: impl Into<String>) -> Self {
        Self {
            scene: Some(scene.into()),
            text: text.into(),
            card_text: card_text.into(),
        }
    }
}

fn schema() -> u32 {
    SCHEMA
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scene;

    fn book(ids: &[&str]) -> Book {
        Book {
            title: "Routes".into(),
            scenes: ids
                .iter()
                .map(|id| Scene {
                    id: (*id).into(),
                    title: (*id).into(),
                    ..Scene::default()
                })
                .collect(),
            ..Book::default()
        }
    }

    #[test]
    fn reports_missing_unreachable_and_dead_end_but_not_cycles() {
        let book = book(&["start", "loop", "lost", "end"]);
        let mut structure = StoryStructure::default();
        structure.set_entry("start");
        structure.add_choice("start", "continue", "loop").unwrap();
        structure.add_choice("loop", "again", "start").unwrap();
        structure.add_choice("loop", "broken", "gone").unwrap();
        structure.toggle_ending("end").unwrap();
        let diagnostics = structure.diagnostics(&book).join("\n");
        assert!(diagnostics.contains("targets missing scene `gone`"));
        assert!(diagnostics.contains("Scene `lost` is unreachable"));
        assert!(diagnostics.contains("Scene `end` is unreachable"));
        assert!(!diagnostics.contains("start` is a dead end"));
        assert!(!diagnostics.contains("loop` is a dead end"));
    }

    #[test]
    fn blocked_path_can_be_replayed_from_the_entry_after_many_visits() -> Result<()> {
        let mut graph = StoryStructure::default();
        graph.set_entry("s0");
        let ids = (0..=40).map(|i| format!("s{i}")).collect::<Vec<_>>();
        for i in 0..40 {
            graph.add_choice(&ids[i], format!("step {i}"), &ids[i + 1])?;
        }
        graph.add_choice("s40", "locked", "s0")?;
        graph.choices.get_mut("s40").unwrap()[0]
            .requires
            .insert("missing".into());
        let book = book(&ids.iter().map(String::as_str).collect::<Vec<_>>());
        let report = graph.diagnostics(&book).join("\n");
        assert!(report.contains("on path s0 → step 0 → step 1"));
        assert!(report.contains("step 38 → step 39."));
        Ok(())
    }

    #[test]
    fn card_diagnostics_group_present_scenes_and_keep_absent_ones_global() {
        let book = book(&["start", "dead", "lost", "end"]);
        let mut structure = StoryStructure::default();
        structure.set_entry("start");
        structure.add_choice("start", "broken", "gone").unwrap();
        structure.add_choice("start", "continue", "dead").unwrap();
        structure.toggle_ending("end").unwrap();

        let diagnostics = structure.diagnostics_by_scene(&book);
        assert_eq!(
            diagnostics.get("dead"),
            Some(&vec!["Dead end: mark as an ending or add a choice.".into()])
        );
        assert_eq!(
            diagnostics.get("lost"),
            Some(&vec!["Unreachable from the entry.".into()])
        );
        let global = diagnostics.get("").unwrap().join("\n");
        assert!(global.contains("targets missing scene `gone`"));
        assert_eq!(diagnostics["end"], ["Unreachable from the entry."]);
        assert!(!diagnostics.contains_key("gone"));
    }

    #[test]
    fn editing_choice_preserves_order_and_unknown_fields() {
        let mut structure = StoryStructure::default();
        structure.add_choice("start", "First", "one").unwrap();
        structure.add_choice("start", "Second", "two").unwrap();
        structure.add_choice("start", "Third", "three").unwrap();
        structure.choices.get_mut("start").unwrap()[1]
            .extra
            .insert("future".into(), Value::Bool(true));
        let expected = structure.choices["start"][1].clone();

        structure
            .edit_choice("start", &expected, "Detour", "four")
            .unwrap();

        let choices = &structure.choices["start"];
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>(),
            ["First", "Detour", "Third"]
        );
        assert_eq!(choices[1].to, "four");
        assert_eq!(choices[1].extra.get("future"), Some(&Value::Bool(true)));
        assert!(
            structure
                .edit_choice("start", &choices[1].clone(), "First", "other")
                .is_err()
        );
        assert_eq!(structure.choices["start"][1].label, "Detour");
    }

    #[test]
    fn editing_a_stale_choice_is_refused() {
        let mut structure = StoryStructure::default();
        structure.add_choice("start", "Go", "one").unwrap();
        let expected = structure.choices["start"][0].clone();
        structure
            .edit_choice("start", &expected, "Go on", "two")
            .unwrap();

        assert!(
            structure
                .edit_choice("start", &expected, "Again", "three")
                .unwrap_err()
                .to_string()
                .contains("was changed")
        );
        assert_eq!(structure.choices["start"][0].label, "Go on");
    }

    #[test]
    fn legacy_graphs_default_conditional_fields_and_reject_invalid_identifiers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("story"))?;
        fs::write(
            root.join(STRUCTURE_PATH),
            r#"{"schema":1,"entry":"start","choices":{"start":[{"label":"Go","to":"end"}]}}"#,
        )?;
        let graph = StoryStructure::load(root)?.expect("graph exists");
        assert!(graph.discoveries.is_empty());
        assert!(graph.choices["start"][0].requires.is_empty());

        let mut invalid = StoryStructure::default();
        invalid.set_entry("not a portable id");
        assert!(invalid.save(root).is_err());
        invalid.entry = Some("start".into());
        invalid
            .discoveries
            .insert("start".into(), BTreeSet::from(["bad flag".into()]));
        assert!(invalid.save(root).is_err());
        Ok(())
    }

    #[test]
    fn conflicting_ending_can_be_inspected_and_repaired() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("story"))?;
        fs::write(
            root.path().join(STRUCTURE_PATH),
            r#"{
            "schema":1, "entry":"a", "endings":["a","b"],
            "choices":{"a":[{"label":"Continue","to":"b"}]}
        }"#,
        )?;
        let book = book(&["a", "b"]);
        let mut graph = StoryStructure::load(root.path())?.unwrap();
        assert!(
            graph
                .report(&book)
                .contains("Ending `a` has outgoing choices")
        );
        assert!(!graph.toggle_ending("a")?);
        graph.save(root.path())?;
        assert!(
            StoryStructure::load(root.path())?
                .unwrap()
                .diagnostics(&book)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn merging_routes_survive_reordering_and_stay_out_of_publication() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut book = Book::create(root, "Crossroads")?;
        for name in ["River", "Hill", "Home"] {
            book.add_scene(root, name)?;
        }
        for scene in &book.scenes {
            fs::write(root.join(scene.path()), &scene.title)?;
        }
        let [start, river, hill, home] = std::array::from_fn(|i| book.scenes[i].id.clone());
        let mut graph = StoryStructure::default();
        graph.set_entry(&start);
        graph.add_choice(&start, "Walk", &hill)?;
        graph.add_choice(&start, "Boat", &river)?;
        graph.add_choice(&river, "Return", &home)?;
        graph.add_choice(&hill, "Return", &home)?;
        assert!(
            graph
                .diagnostics(&book)
                .iter()
                .any(|s| s.contains("dead end"))
        );
        graph.toggle_ending(&home)?;
        assert!(graph.add_choice(&home, "Again", &start).is_err());
        assert!(graph.toggle_ending(&start).is_err());
        graph.save(root)?;
        book.scenes.reverse();
        book.save(root)?;
        let loaded = StoryStructure::load(root)?.unwrap();
        assert_eq!(loaded.choices[&start][0].to, hill);
        assert!(loaded.diagnostics(&Book::load(root)?).is_empty());
        let text = fs::read_to_string(crate::compile(root, &book, "md")?)?;
        assert!(text.find("Home").unwrap() < text.find("Opening").unwrap());
        assert!(!text.contains("Boat"));
        Ok(())
    }

    #[test]
    fn empty_graph_is_not_persisted_and_nonempty_graph_round_trips() {
        let root = tempfile::tempdir().unwrap();
        let structure = StoryStructure::default();
        structure.save(root.path()).unwrap();
        assert!(!root.path().join(STRUCTURE_PATH).exists());

        let mut structure = StoryStructure::default();
        structure.set_entry("scene-001");
        structure
            .add_choice("scene-001", "Leave", "scene-002")
            .unwrap();
        structure.save(root.path()).unwrap();
        assert_eq!(StoryStructure::load(root.path()).unwrap(), Some(structure));
    }

    #[test]
    fn alternate_graph_edits_are_isolated_from_the_original() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mut book = Book::create(root, "Routes")?;
        book.add_scene(root, "Second")?;
        let [start, second] = std::array::from_fn(|index| book.scenes[index].id.clone());
        let mut original = StoryStructure::default();
        original.set_entry(&start);
        original.add_choice(&start, "Continue", &second)?;
        original.save(root)?;

        let alternate = book.create_alternate(root, "Revision")?;
        let alternate_root = root.join(".qt/alternates").join(&alternate.id);
        let alternate_book = Book::load_alternate(root, &alternate.id)?;
        let mut revised = StoryStructure::load(&alternate_root)?.unwrap();
        let expected = revised.choices[&start][0].clone();
        revised.edit_choice(&start, &expected, "Take the side path", &second)?;
        revised.save(&alternate_root)?;

        assert_eq!(
            StoryStructure::load(root)?.unwrap().choices[&start][0].label,
            "Continue"
        );
        assert_eq!(
            StoryStructure::load(&alternate_root)?.unwrap().choices[&start][0].label,
            "Take the side path"
        );
        assert_eq!(alternate_book.scenes, book.scenes);
        Ok(())
    }
}
