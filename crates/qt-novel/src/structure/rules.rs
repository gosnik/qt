//! Public choice rules. These never consult or modify the private notebook.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChoiceRules {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub forbids: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub grant: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub remove: BTreeSet<String>,
    /// Keys are directed pairs (from>to). Empty values match an unset relationship.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub requires_relationships: BTreeMap<String, String>,
    /// Empty values clear a relationship.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub relationships: BTreeMap<String, String>,
}

impl ChoiceRules {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn validate(&self, requires: &BTreeSet<String>) -> Result<()> {
        for flag in self.forbids.iter().chain(&self.grant).chain(&self.remove) {
            validate_identifier(flag, "flag")?;
        }
        ensure!(
            requires.is_disjoint(&self.forbids),
            "A choice cannot both require and forbid the same discovery"
        );
        ensure!(
            self.grant.is_disjoint(&self.remove),
            "A choice cannot both grant and remove the same discovery"
        );
        for (pair, value) in self
            .relationships
            .iter()
            .chain(&self.requires_relationships)
        {
            let (from, to) = pair
                .split_once('>')
                .context("Use from>to for a directed relationship")?;
            validate_identifier(from, "relationship source")?;
            validate_identifier(to, "relationship target")?;
            if !value.is_empty() {
                validate_identifier(value, "relationship state")?;
            }
        }
        Ok(())
    }

    pub fn parse_relationships(input: &str) -> Result<BTreeMap<String, String>> {
        let mut result = BTreeMap::new();
        for item in input.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (pair, value) = item
                .split_once('=')
                .context("Use from>to=state, or from>to= to clear")?;
            let pair = pair.trim();
            ensure!(
                result
                    .insert(pair.to_owned(), value.trim().to_owned())
                    .is_none(),
                "Duplicate relationship {pair}"
            );
        }
        Ok(result)
    }

    pub fn pairs(values: &BTreeMap<String, String>) -> String {
        values
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn list(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(", ")
}

impl Choice {
    pub fn conditional(&self) -> bool {
        !self.requires.is_empty()
            || !self.rules.forbids.is_empty()
            || !self.rules.requires_relationships.is_empty()
    }
    pub(super) fn description(&self) -> String {
        self.rules.description(&self.requires)
    }
}

impl ChoiceRules {
    pub(crate) fn description(&self, requires: &BTreeSet<String>) -> String {
        let mut fields = Vec::new();
        for (name, set) in [
            ("requires", requires),
            ("forbids", &self.forbids),
            ("grant", &self.grant),
            ("remove", &self.remove),
        ] {
            if !set.is_empty() {
                fields.push(format!("{name} {}", list(set)));
            }
        }
        for (name, map) in [
            ("needs", &self.requires_relationships),
            ("set", &self.relationships),
        ] {
            if !map.is_empty() {
                fields.push(format!("{name} {}", ChoiceRules::pairs(map)));
            }
        }
        if fields.is_empty() {
            String::new()
        } else {
            format!(" ({})", fields.join(" · "))
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RouteState<'a> {
    pub(super) flags: BTreeSet<&'a str>,
    pub(super) links: BTreeMap<&'a str, &'a str>,
}

impl<'a> RouteState<'a> {
    pub(crate) fn enter(&mut self, graph: &'a StoryStructure, scene: &str) {
        if let Some(gained) = graph.discoveries.get(scene) {
            self.flags.extend(gained.iter().map(String::as_str));
        }
    }

    pub(crate) fn allows(&self, choice: &Choice) -> bool {
        choice
            .requires
            .iter()
            .all(|id| self.flags.contains(id.as_str()))
            && choice
                .rules
                .forbids
                .iter()
                .all(|id| !self.flags.contains(id.as_str()))
            && choice
                .rules
                .requires_relationships
                .iter()
                .all(|(pair, wanted)| {
                    self.links.get(pair.as_str()).copied().unwrap_or("") == wanted
                })
    }

    pub(crate) fn follow(&mut self, graph: &'a StoryStructure, choice: &'a Choice) {
        for id in &choice.rules.remove {
            self.flags.remove(id.as_str());
        }
        self.flags
            .extend(choice.rules.grant.iter().map(String::as_str));
        for (pair, value) in &choice.rules.relationships {
            if value.is_empty() {
                self.links.remove(pair.as_str());
            } else {
                self.links.insert(pair, value);
            }
        }
        self.enter(graph, &choice.to);
    }

    pub(crate) fn summary(&self) -> String {
        let mut lines = Vec::new();
        if !self.flags.is_empty() {
            lines.push(format!(
                "Discoveries · {}",
                self.flags.iter().copied().collect::<Vec<_>>().join(", ")
            ));
        }
        if !self.links.is_empty() {
            lines.push(format!(
                "Relationships · {}",
                self.links
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        lines.join("\n")
    }
}
