//! Public choice rules. These never consult or modify the private notebook.
use super::*;

/// A bounded counter guard and optional effect on a choice. Counters start at
/// zero. A transition is unavailable if its result would leave the domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterRule {
    pub id: String,
    #[serde(default)]
    pub min: u16,
    #[serde(default = "counter_max")]
    pub max: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<i16>,
}

fn counter_max() -> u16 {
    CounterRule::MAX
}

impl Default for CounterRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            min: 0,
            max: Self::MAX,
            set: None,
            add: None,
        }
    }
}

impl CounterRule {
    pub const MAX: u16 = 9999;

    pub fn validate(&self) -> Result<()> {
        validate_identifier(&self.id, "counter")?;
        ensure!(
            self.min <= self.max && self.max <= Self::MAX,
            "Counter bounds must be within 0..=9999."
        );
        ensure!(
            self.set.is_none() || self.add.is_none(),
            "A counter cannot be both set and adjusted."
        );
        ensure!(
            self.set.is_none_or(|v| v <= Self::MAX),
            "Counter value must be within 0..=9999."
        );
        ensure!(self.add != Some(0), "Counter adjustment must be nonzero.");
        ensure!(
            self.min != 0 || self.max != Self::MAX || self.set.is_some() || self.add.is_some(),
            "Counter rule has no guard or effect."
        );
        ensure!(
            !(self.min == self.max && self.set == Some(self.min)),
            "Counter effect cannot change the guarded value."
        );
        if let Some(delta) = self.add {
            let delta = i32::from(delta);
            let low = i32::from(self.min).max(-delta);
            let high = i32::from(self.max).min(i32::from(Self::MAX) - delta);
            ensure!(
                low <= high,
                "Counter adjustment cannot produce an in-range result under this guard."
            );
        }
        Ok(())
    }

    fn result(&self, before: u16) -> Option<u16> {
        if before < self.min
            || before > self.max
            || before > Self::MAX
            || (self.set.is_some() && self.add.is_some())
        {
            return None;
        }
        let after = self
            .set
            .map(i32::from)
            .unwrap_or_else(|| i32::from(before) + self.add.map_or(0, i32::from));
        (0..=i32::from(Self::MAX))
            .contains(&after)
            .then_some(after as u16)
    }
}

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counter: Option<CounterRule>,
}

impl ChoiceRules {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn validate(&self, requires: &BTreeSet<String>) -> Result<()> {
        if let Some(counter) = &self.counter {
            counter.validate()?;
        }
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
            || self
                .rules
                .counter
                .as_ref()
                .is_some_and(|c| c.min != 0 || c.max != CounterRule::MAX || c.add.is_some())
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
        if let Some(counter) = &self.counter {
            let mut value = format!("{} in {}..={}", counter.id, counter.min, counter.max);
            if let Some(set) = counter.set {
                value.push_str(&format!(", set {set}"));
            }
            if let Some(add) = counter.add {
                value.push_str(&format!(", add {add:+}"));
            }
            fields.push(format!("counter {value}"));
        }
        if fields.is_empty() {
            String::new()
        } else {
            format!(" ({})", fields.join(" · "))
        }
    }
}

/// Effective changes, in application order. A choice precedes destination discoveries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteEffect<'a> {
    Discovered(&'a str),
    Granted(&'a str),
    Removed(&'a str),
    Relationship {
        pair: &'a str,
        before: Option<&'a str>,
        after: Option<&'a str>,
    },
    Counter {
        id: &'a str,
        before: u16,
        after: u16,
    },
}

impl std::fmt::Display for RouteEffect<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Discovered(id) => write!(f, "Discovered · {id}"),
            Self::Granted(id) => write!(f, "Gained · {id}"),
            Self::Removed(id) => write!(f, "Lost · {id}"),
            Self::Counter { id, before, after } => write!(f, "{id} · {before} → {after}"),
            Self::Relationship {
                pair,
                before,
                after,
            } => write!(
                f,
                "{} · {} → {}",
                pair.replace('>', " → "),
                before.unwrap_or("unset"),
                after.unwrap_or("unset")
            ),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RouteState<'a> {
    pub(crate) flags: BTreeSet<&'a str>,
    pub(crate) links: BTreeMap<&'a str, &'a str>,
    pub(crate) counters: BTreeMap<&'a str, u16>,
}

impl<'a> RouteState<'a> {
    pub(crate) fn enter(&mut self, graph: &'a StoryStructure, scene: &str) {
        self.enter_recording(graph, scene, |_| {});
    }

    pub(crate) fn enter_recording(
        &mut self,
        graph: &'a StoryStructure,
        scene: &str,
        mut record: impl FnMut(RouteEffect<'a>),
    ) {
        if let Some(gained) = graph.discoveries.get(scene) {
            for id in gained {
                if self.flags.insert(id) {
                    record(RouteEffect::Discovered(id));
                }
            }
        }
    }

    pub(crate) fn has_all(&self, required: &BTreeSet<String>) -> bool {
        required.iter().all(|id| self.flags.contains(id.as_str()))
    }

    pub(crate) fn allows(&self, choice: &Choice) -> bool {
        self.has_all(&choice.requires)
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
            && choice.rules.counter.as_ref().is_none_or(|rule| {
                rule.result(self.counters.get(rule.id.as_str()).copied().unwrap_or(0))
                    .is_some()
            })
    }

    pub(crate) fn follow(&mut self, graph: &'a StoryStructure, choice: &'a Choice) {
        self.follow_recording(graph, choice, |_| {});
    }

    pub(crate) fn follow_recording(
        &mut self,
        graph: &'a StoryStructure,
        choice: &'a Choice,
        mut record: impl FnMut(RouteEffect<'a>),
    ) {
        for id in &choice.rules.remove {
            if self.flags.remove(id.as_str()) {
                record(RouteEffect::Removed(id));
            }
        }
        for id in &choice.rules.grant {
            if self.flags.insert(id) {
                record(RouteEffect::Granted(id));
            }
        }
        for (pair, value) in &choice.rules.relationships {
            let after = (!value.is_empty()).then_some(value.as_str());
            let before = match after {
                Some(value) => self.links.insert(pair, value),
                None => self.links.remove(pair.as_str()),
            };
            if before != after {
                record(RouteEffect::Relationship {
                    pair,
                    before,
                    after,
                });
            }
        }
        if let Some(rule) = &choice.rules.counter {
            let before = self.counters.get(rule.id.as_str()).copied().unwrap_or(0);
            if let Some(after) = rule.result(before)
                && before != after
            {
                if after == 0 {
                    self.counters.remove(rule.id.as_str());
                } else {
                    self.counters.insert(&rule.id, after);
                }
                record(RouteEffect::Counter {
                    id: &rule.id,
                    before,
                    after,
                });
            }
        }
        self.enter_recording(graph, &choice.to, record);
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
        if !self.counters.is_empty() {
            lines.push(format!(
                "Counters · {}",
                self.counters
                    .iter()
                    .map(|(id, value)| format!("{id}={value}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        lines.join("\n")
    }
}
