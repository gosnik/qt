//! Reader-edition comparison using stable package IDs.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Result, bail};

use super::{ReaderChoice, ReaderPackage, ReaderScene, load_reader_package};

/// Compare two validated reader packages belonging to the same story.
pub fn compare_reader_packages(before: &Path, after: &Path) -> Result<String> {
    let before = load_reader_package(before)?;
    let after = load_reader_package(after)?;
    if before.story_id != after.story_id {
        bail!(
            "cannot compare unrelated reader packages: story ids `{}` and `{}` differ",
            before.story_id,
            after.story_id
        );
    }
    Ok(Comparison::new(&before, &after).render())
}

struct Comparison<'a> {
    before: &'a ReaderPackage,
    after: &'a ReaderPackage,
    before_revision: String,
    after_revision: String,
    changes: Vec<String>,
}

impl<'a> Comparison<'a> {
    fn new(before: &'a ReaderPackage, after: &'a ReaderPackage) -> Self {
        Self {
            before,
            after,
            before_revision: before.revision_id(),
            after_revision: after.revision_id(),
            changes: Vec::new(),
        }
    }

    fn render(mut self) -> String {
        self.revision();
        self.metadata();
        self.scenes();
        self.order();
        self.entry();
        self.choices();
        self.discoveries();
        self.inventory();
        self.endings();
        if self.changes.is_empty() {
            return "No reader-facing changes.\n".into();
        }
        let mut result = format!("Reader edition changes for `{}`:\n", self.before.story_id);
        for change in self.changes {
            result.push_str(&format!("- {change}\n"));
        }
        result
    }

    fn revision(&mut self) {
        if self.before_revision != self.after_revision {
            self.changes.push(format!(
                "Revision changed from `{}` to `{}`.",
                self.before_revision, self.after_revision
            ));
        }
    }

    fn metadata(&mut self) {
        if self.before.author != self.after.author {
            self.changes.push(format!(
                "Author changed from {} to {}.",
                quote(&self.before.author),
                quote(&self.after.author)
            ));
        }
        if self.before.title != self.after.title {
            self.changes.push(format!(
                "Story title changed from {} to {}.",
                quote(&self.before.title),
                quote(&self.after.title)
            ));
        }
    }

    fn scenes(&mut self) {
        let old = scenes_by_id(&self.before.scenes);
        let new = scenes_by_id(&self.after.scenes);
        for (id, scene) in &old {
            if !new.contains_key(id) {
                self.changes.push(format!(
                    "Scene `{id}` ({}) was removed.",
                    quote(&scene.title)
                ));
            }
        }
        for (id, scene) in &new {
            if !old.contains_key(id) {
                self.changes
                    .push(format!("Scene `{id}` ({}) was added.", quote(&scene.title)));
            }
        }
        for (id, old_scene) in old {
            let Some(new_scene) = new.get(id) else {
                continue;
            };
            if old_scene.title != new_scene.title {
                self.changes.push(format!(
                    "Scene `{id}` was renamed from {} to {}.",
                    quote(&old_scene.title),
                    quote(&new_scene.title)
                ));
            }
            if old_scene.markdown != new_scene.markdown {
                self.changes.push(format!("Prose changed in scene `{id}`."));
            }
            if old_scene.variant != new_scene.variant {
                self.changes
                    .push(format!("Conditional prose changed in scene `{id}`."));
            }
        }
    }

    fn order(&mut self) {
        let ids = |edition: &'a ReaderPackage| {
            edition
                .scenes
                .iter()
                .map(|scene| scene.id.as_str())
                .collect::<Vec<_>>()
        };
        let old_order = ids(self.before);
        let new_order = ids(self.after);
        if reordered(&old_order, &new_order) {
            self.changes.push(format!(
                "Scene order changed from {} to {}.",
                order(&old_order),
                order(&new_order)
            ));
        }
    }

    fn entry(&mut self) {
        if self.before.entry != self.after.entry {
            self.changes.push(format!(
                "Entry scene changed from `{}` to `{}`.",
                self.before.entry, self.after.entry
            ));
        }
    }

    fn choices(&mut self) {
        let sources = self
            .before
            .choices
            .keys()
            .chain(self.after.choices.keys())
            .collect::<BTreeSet<_>>();
        for source in sources {
            let old = self
                .before
                .choices
                .get(source)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let new = self
                .after
                .choices
                .get(source)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let old_labels = choices_by_label(old);
            let new_labels = choices_by_label(new);
            for (label, choice) in &old_labels {
                match new_labels.get(label) {
                    None => self.changes.push(format!(
                        "Choice from `{source}` was removed: {}.",
                        choice_text(choice)
                    )),
                    Some(replacement) if *choice != *replacement => self.changes.push(format!(
                        "Choice from `{source}` changed: {} is now {}.",
                        choice_text(choice),
                        choice_text(replacement)
                    )),
                    _ => {}
                }
            }
            for (label, choice) in &new_labels {
                if !old_labels.contains_key(label) {
                    self.changes.push(format!(
                        "Choice from `{source}` was added: {}.",
                        choice_text(choice)
                    ));
                }
            }
            let old_order = old
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>();
            let new_order = new
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>();
            if reordered(&old_order, &new_order) {
                self.changes.push(format!(
                    "Choice order from `{source}` changed from {} to {}.",
                    order(&old_order),
                    order(&new_order)
                ));
            }
        }
    }

    fn discoveries(&mut self) {
        let scenes = self
            .before
            .discoveries
            .keys()
            .chain(self.after.discoveries.keys())
            .collect::<BTreeSet<_>>();
        for scene in scenes {
            let old = self
                .before
                .discoveries
                .get(scene)
                .cloned()
                .unwrap_or_default();
            let new = self
                .after
                .discoveries
                .get(scene)
                .cloned()
                .unwrap_or_default();
            let removed = old.difference(&new).cloned().collect::<Vec<_>>();
            let added = new.difference(&old).cloned().collect::<Vec<_>>();
            if !removed.is_empty() {
                self.changes.push(format!(
                    "Scene `{scene}` no longer discovers {}.",
                    flags(&removed)
                ));
            }
            if !added.is_empty() {
                self.changes
                    .push(format!("Scene `{scene}` now discovers {}.", flags(&added)));
            }
        }
    }

    fn endings(&mut self) {
        for scene in self.before.endings.difference(&self.after.endings) {
            self.changes
                .push(format!("Scene `{scene}` is no longer an ending."));
        }
        for scene in self.after.endings.difference(&self.before.endings) {
            self.changes
                .push(format!("Scene `{scene}` is now an ending."));
        }
    }

    fn inventory(&mut self) {
        let ids = self
            .before
            .inventory_items
            .keys()
            .chain(self.after.inventory_items.keys())
            .collect::<BTreeSet<_>>();
        for id in ids {
            match (
                self.before.inventory_items.get(id),
                self.after.inventory_items.get(id),
            ) {
                (None, Some(name)) => self
                    .changes
                    .push(format!("Inventory item `{id}` added as {name:?}.")),
                (Some(name), None) => self
                    .changes
                    .push(format!("Inventory item `{id}` removed ({name:?}).")),
                (Some(old), Some(new)) if old != new => self.changes.push(format!(
                    "Inventory item `{id}` renamed from {old:?} to {new:?}."
                )),
                _ => {}
            }
        }
    }
}

fn scenes_by_id(scenes: &[ReaderScene]) -> BTreeMap<&str, &ReaderScene> {
    scenes
        .iter()
        .map(|scene| (scene.id.as_str(), scene))
        .collect()
}
fn choices_by_label(choices: &[ReaderChoice]) -> BTreeMap<&str, &ReaderChoice> {
    choices
        .iter()
        .map(|choice| (choice.label.as_str(), choice))
        .collect()
}
fn reordered(old: &[&str], new: &[&str]) -> bool {
    let old_set = old.iter().copied().collect::<BTreeSet<_>>();
    let new_set = new.iter().copied().collect::<BTreeSet<_>>();
    old.iter()
        .copied()
        .filter(|id| new_set.contains(id))
        .ne(new.iter().copied().filter(|id| old_set.contains(id)))
}
fn flags<T: AsRef<str>>(flags: &[T]) -> String {
    flags
        .iter()
        .map(|flag| format!("`{}`", flag.as_ref()))
        .collect::<Vec<_>>()
        .join(", ")
}
fn order(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(" → ")
}
fn quote(value: &str) -> String {
    format!("“{value}”")
}
fn choice_text(choice: &ReaderChoice) -> String {
    format!(
        "{} → `{}`{}",
        quote(&choice.label),
        choice.to,
        choice.rules.description(&choice.requires)
    )
}

#[cfg(test)]
mod tests {
    use super::compare_reader_packages;
    use std::{fs, path::Path};

    fn package(root: &Path, json: &str, scenes: &[(&str, &str)]) {
        fs::create_dir_all(root.join("manuscript")).unwrap();
        fs::write(root.join("reader-package.json"), json).unwrap();
        for (id, text) in scenes {
            fs::write(root.join("manuscript").join(format!("{id}.md")), text).unwrap();
        }
    }

    #[test]
    fn reports_distinct_changes() {
        let before = tempfile::tempdir().unwrap();
        let after = tempfile::tempdir().unwrap();
        package(
            before.path(),
            r#"{"schema":2,"story_id":"mystery","title":"Case","scenes":[{"id":"start","title":"Door"},{"id":"clue","title":"Clue"},{"id":"end","title":"End"}],"entry":"start","discoveries":{"clue":["key"]},"choices":{"start":[{"label":"Enter","to":"clue"},{"label":"Leave","to":"end"}],"clue":[{"label":"Finish","to":"end","requires":["key"]}]},"endings":["end"]}"#,
            &[("start", "old"), ("clue", "same"), ("end", "old")],
        );
        package(
            after.path(),
            r#"{"schema":2,"story_id":"mystery","title":"Solved Case","scenes":[{"id":"clue","title":"Key Clue"},{"id":"start","title":"Door"},{"id":"finale","title":"Finale"}],"entry":"clue","discoveries":{"start":["map"]},"choices":{"start":[{"label":"Leave","to":"finale"},{"label":"Enter","to":"clue"}],"clue":[{"label":"Finish","to":"finale","requires":["map"]}]},"endings":["finale"]}"#,
            &[("start", "new"), ("clue", "same"), ("finale", "new")],
        );
        let report = compare_reader_packages(before.path(), after.path()).unwrap();
        for expected in [
            "Revision changed from",
            "Story title changed",
            "was removed",
            "was added",
            "was renamed",
            "Prose changed",
            "Scene order changed",
            "Entry scene changed",
            "Choice from `start` changed",
            "Choice order from `start`",
            "no longer discovers",
            "now discovers",
            "no longer an ending",
            "now an ending",
        ] {
            assert!(report.contains(expected), "{expected}: {report}");
        }
    }

    #[test]
    fn reports_revision_ids_for_a_prose_only_edit() {
        let before = tempfile::tempdir().unwrap();
        let after = tempfile::tempdir().unwrap();
        let manifest = r#"{"schema":1,"story_id":"story","title":"Story","scenes":[{"id":"start"}],"entry":"start","endings":["start"]}"#;
        package(before.path(), manifest, &[("start", "before")]);
        package(after.path(), manifest, &[("start", "after")]);

        let report = compare_reader_packages(before.path(), after.path()).unwrap();
        assert!(report.contains("Revision changed from `"), "{report}");
        assert!(
            report.contains("Prose changed in scene `start`."),
            "{report}"
        );
    }

    #[test]
    fn accepts_legacy_json_and_rejects_other_stories() {
        let before = tempfile::tempdir().unwrap();
        let after = tempfile::tempdir().unwrap();
        package(
            before.path(),
            r#"{"schema":1,"story_id":"one","title":"One","scenes":[{"id":"start"}],"entry":"start","endings":["start"]}"#,
            &[("start", "same")],
        );
        package(
            after.path(),
            r#"{"schema":1,"story_id":"two","title":"Two","scenes":[{"id":"start"}],"entry":"start","endings":["start"]}"#,
            &[("start", "same")],
        );
        assert!(
            compare_reader_packages(before.path(), after.path())
                .unwrap_err()
                .to_string()
                .contains("unrelated reader packages")
        );
    }
}
