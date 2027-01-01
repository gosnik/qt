//! Typed preview for a bounded SugarCube subset. No imported code is run.
//! Saves store only the exact source revision and visible choice indices,
//! so loading cannot inject variables or bypass a guard.
mod author;
mod guard;
mod parser;
pub use author::{StateField, StateForm, StateValue};
pub use guard::Comparison;
use guard::Guard;

/// A native preview blocker in the current decoded draft.
#[derive(Debug)]
pub struct Issue {
    pub passage: Option<std::sync::Arc<str>>,
    /// UTF-8 bytes in the passage body, never the enclosing Twee or HTML.
    pub span: Option<std::ops::Range<usize>>,
    pub line: Option<usize>,
    pub choice: Option<String>,
    pub message: String,
}

use crate::TwineSource;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_MOVES: usize = 512;
type State = BTreeMap<String, Scalar>;

#[derive(Clone)]
enum Scalar {
    Flag(bool),
    Counter(i32),
    Inventory(Arc<Vec<String>>),
}

enum Effect {
    Set(String, Scalar),
    Add(String, i32),
    Acquire(String, String),
    Remove(String, String),
}

struct Link {
    target_range: std::ops::Range<usize>,
    bare: bool,
    label: String,
    target: String,
    effects: Vec<Effect>,
}

enum Item {
    Text(String),
    Print(String),
    Choice(Link),
    Include {
        target: String,
        range: std::ops::Range<usize>,
    },
    Conditional(Guard, Vec<Item>, Vec<Item>),
}

pub struct Story {
    testing: bool,
    revision: String,
    initial: State,
    start: String,
    passages: BTreeMap<String, Vec<Item>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    revision: String,
    moves: Vec<usize>,
}

pub struct Player<'a> {
    story: &'a Story,
    history: Vec<(&'a str, State)>,
    moves: Vec<usize>,
}

pub struct Page {
    pub passage: String,
    pub prose: String,
    pub choices: Vec<String>,
    pub variables: BTreeMap<String, Value>,
}

impl Story {
    fn validate_inventory(&self) -> Result<()> {
        ensure!(
            self.inventory_items()
                .values()
                .all(|items| items.len() <= 64),
            "An inventory may reference at most 64 distinct items"
        );
        Ok(())
    }

    /// Statically named items in each declared inventory. Collection editing
    /// stays in source; this list also supplies disposable test-entry controls.
    pub fn inventory_items(&self) -> BTreeMap<String, Vec<String>> {
        fn visit(items: &[Item], names: &mut BTreeMap<String, BTreeSet<String>>) {
            for item in items {
                match item {
                    Item::Choice(link) => {
                        for effect in &link.effects {
                            if let Effect::Set(name, Scalar::Inventory(items)) = effect {
                                names
                                    .entry(name.clone())
                                    .or_default()
                                    .extend(items.iter().cloned());
                            } else if let Effect::Acquire(name, item) | Effect::Remove(name, item) =
                                effect
                            {
                                names.entry(name.clone()).or_default().insert(item.clone());
                            }
                        }
                    }
                    Item::Conditional(guard, yes, no) => {
                        guard.inventory_items(names);
                        visit(yes, names);
                        visit(no, names);
                    }
                    _ => (),
                }
            }
        }
        let mut names = BTreeMap::new();
        for (name, value) in &self.initial {
            if let Scalar::Inventory(items) = value {
                names.insert(name.clone(), items.iter().cloned().collect());
            }
        }
        for items in self.passages.values() {
            visit(items, &mut names);
        }
        names
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect()
    }

    /// A disposable entry point. Checkpoints are namespaced by the exact
    /// test configuration, even when it equals the published start state.
    pub fn test_from(mut self, passage: &str, values: &BTreeMap<String, Value>) -> Result<Self> {
        use sha2::{Digest, Sha256};
        ensure!(
            self.passages.contains_key(passage),
            "Choose a playable passage"
        );
        ensure!(
            values.keys().eq(self.initial.keys()),
            "Test variables must match StoryInit"
        );
        let inventories = self.inventory_items();
        for (name, value) in &mut self.initial {
            let proposal = &values[name];
            *value = match value {
                Scalar::Flag(_) => {
                    Scalar::Flag(proposal.as_bool().context("Expected a Boolean flag")?)
                }
                Scalar::Counter(_) => Scalar::Counter(
                    proposal
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .context("Expected a signed 32-bit counter")?,
                ),
                Scalar::Inventory(_) => {
                    let items = proposal.as_array().context("Expected an inventory array")?;
                    ensure!(items.len() <= 64, "Inventory exceeds 64 items");
                    let mut seen = BTreeSet::new();
                    let mut result = Vec::new();
                    for item in items {
                        let item = item.as_str().context("Expected an inventory item name")?;
                        ensure!(
                            parser::item_name(item)
                                && inventories[name].iter().any(|n| n == item)
                                && seen.insert(item),
                            "Unknown or duplicate inventory item"
                        );
                        result.push(item.to_owned());
                    }
                    Scalar::Inventory(Arc::new(result))
                }
            };
        }
        self.start = passage.to_owned();
        self.testing = true;
        self.revision = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(
                "qt.sugarcube.test.v1",
                &self.revision,
                passage,
                values
            ))?)
        );
        Ok(self)
    }

    pub fn test_entry(&self) -> Option<&str> {
        self.testing.then_some(&self.start)
    }

    pub fn player(&self) -> Player<'_> {
        Player {
            story: self,
            history: vec![(&self.start, self.initial.clone())],
            moves: vec![],
        }
    }
    pub fn resume(&self, input: &str) -> Result<Player<'_>> {
        ensure!(input.len() <= 8192, "Oversized preview save");
        let save: Save = serde_json::from_str(input)?;
        ensure!(
            save.revision == self.revision && save.moves.len() <= MAX_MOVES,
            "Incompatible preview save"
        );
        let mut player = self.player();
        for index in save.moves {
            player.choose(index)?;
        }
        Ok(player)
    }
}

fn render<'a>(
    items: &'a [Item],
    vars: &State,
    story: &'a Story,
    text: &mut String,
    choices: &mut Vec<&'a Link>,
) {
    for item in items {
        match item {
            Item::Text(s) => text.push_str(s),
            Item::Print(name) => match &vars[name] {
                Scalar::Flag(v) => text.push_str(if *v { "true" } else { "false" }),
                Scalar::Counter(v) => text.push_str(&v.to_string()),
                Scalar::Inventory(items) => text.push_str(&items.len().to_string()),
            },
            Item::Choice(link) => choices.push(link),
            Item::Include { target, .. } => {
                render(&story.passages[target], vars, story, text, choices)
            }
            Item::Conditional(guard, yes, no) => render(
                if guard.allows(vars) { yes } else { no },
                vars,
                story,
                text,
                choices,
            ),
        }
    }
}

impl<'a> Player<'a> {
    fn visible(&self) -> (String, Vec<&'a Link>) {
        let (name, state) = &self.history[self.moves.len()];
        let mut text = String::new();
        let mut links = vec![];
        render(
            &self.story.passages[*name],
            state,
            self.story,
            &mut text,
            &mut links,
        );
        (text, links)
    }

    /// Evaluate each occurrence separately. One included choice can appear
    /// under several different guards in the same passage.
    pub fn inspect_routes(&self) -> Vec<(Route, bool)> {
        let (name, state) = &self.history[self.moves.len()];
        self.story.route_evidence(name, Some(state))
    }

    pub fn page(&self) -> Page {
        let (name, vars) = &self.history[self.moves.len()];
        let (text, links) = self.visible();
        Page {
            passage: name.to_string(),
            prose: text.trim().to_owned(),
            choices: links.iter().map(|l| l.label.clone()).collect(),
            variables: vars
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Scalar::Flag(b) => json!(b),
                            Scalar::Counter(n) => json!(n),
                            Scalar::Inventory(items) => json!(items.as_ref()),
                        },
                    )
                })
                .collect(),
        }
    }

    pub fn choose(&mut self, index: usize) -> Result<()> {
        ensure!(
            self.moves.len() < MAX_MOVES,
            "Preview history limit reached"
        );
        let (_, links) = self.visible();
        let link = links.get(index).context("Choice unavailable")?;
        let mut next = self.history[self.moves.len()].1.clone();
        for effect in &link.effects {
            match effect {
                Effect::Set(k, v) => {
                    next.insert(k.clone(), v.clone());
                }
                Effect::Add(k, delta) => {
                    let Some(Scalar::Counter(n)) = next.get_mut(k) else {
                        anyhow::bail!("Unknown counter")
                    };
                    *n = n.checked_add(*delta).context("Counter overflow")?;
                }
                Effect::Acquire(k, item) | Effect::Remove(k, item) => {
                    let Some(Scalar::Inventory(items)) = next.get_mut(k) else {
                        anyhow::bail!("Unknown inventory");
                    };
                    let items = Arc::make_mut(items);
                    if matches!(effect, Effect::Acquire(_, _)) {
                        if !items.contains(item) {
                            ensure!(items.len() < 64, "Inventory limit reached");
                            items.push(item.clone());
                        }
                    } else {
                        items.retain(|v| v != item);
                    }
                }
            }
        }
        self.history.push((&link.target, next));
        self.moves.push(index);
        Ok(())
    }

    pub fn back(&mut self) -> bool {
        if self.moves.pop().is_none() {
            return false;
        }
        self.history.pop();
        true
    }

    pub fn save(&self) -> String {
        json!({"revision":self.story.revision,"moves":self.moves}).to_string()
    }
}

/// Static route evidence. Retain source order and both sides of conditionals,
/// including multiple choices from the same passage to the same destination.
pub struct Route {
    pub label: String,
    pub target: String,
    pub conditions: Vec<std::sync::Arc<str>>,
    pub effects: Vec<String>,
}

impl Story {
    pub fn routes(&self, passage: &str) -> Vec<Route> {
        self.route_evidence(passage, None)
            .into_iter()
            .map(|(route, _)| route)
            .collect()
    }

    fn route_evidence(&self, passage: &str, state: Option<&State>) -> Vec<(Route, bool)> {
        use std::sync::Arc;
        fn walk(
            story: &Story,
            items: &[Item],
            state: Option<&State>,
            conditions: &mut Vec<Arc<str>>,
            out: &mut Vec<(Route, bool)>,
        ) {
            for item in items {
                match item {
                    Item::Choice(link) => {
                        let effects = link
                            .effects
                            .iter()
                            .map(|effect| match effect {
                                Effect::Set(k, Scalar::Flag(v)) => format!("${k} = {v}"),
                                Effect::Set(k, Scalar::Counter(v)) => format!("${k} = {v}"),
                                Effect::Set(k, Scalar::Inventory(items)) => {
                                    format!("${k} = {items:?}")
                                }
                                Effect::Add(k, n) => format!("${k} += {n}"),
                                Effect::Acquire(k, item) => format!("${k}.pushUnique(\"{item}\")"),
                                Effect::Remove(k, item) => format!("${k}.delete(\"{item}\")"),
                            })
                            .collect();
                        out.push((
                            Route {
                                label: link.label.clone(),
                                target: link.target.clone(),
                                conditions: conditions.clone(),
                                effects,
                            },
                            state.is_some(),
                        ));
                    }
                    Item::Conditional(guard, yes, no) => {
                        let matches = state.is_some_and(|s| guard.allows(s));
                        let condition = &guard.expression;
                        conditions.push(Arc::from(condition.as_str()));
                        walk(story, yes, state.filter(|_| matches), conditions, out);
                        conditions.pop();
                        if !no.is_empty() {
                            conditions.push(Arc::from(format!("not ({condition})")));
                            walk(story, no, state.filter(|_| !matches), conditions, out);
                            conditions.pop();
                        }
                    }
                    Item::Include { target, .. } => {
                        walk(story, &story.passages[target], state, conditions, out)
                    }
                    Item::Text(_) | Item::Print(_) => (),
                }
            }
        }
        let mut out = vec![];
        if let Some(items) = self.passages.get(passage) {
            walk(self, items, state, &mut vec![], &mut out);
        }
        out
    }
}

impl Story {
    /// Return source patches for parsed targets only. A bare [[Name]] gains
    /// an explicit display label so the visible choice stays unchanged.
    pub(crate) fn retarget(
        &self,
        passage: &str,
        body: &str,
        renames: &BTreeMap<String, String>,
    ) -> String {
        fn visit(items: &[Item], renames: &BTreeMap<String, String>, out: &mut String) {
            for item in items.iter().rev() {
                match item {
                    Item::Choice(link) => {
                        let from = &link.target;
                        let Some(to) = renames.get(from) else {
                            continue;
                        };
                        if link.bare {
                            out.replace_range(link.target_range.clone(), &format!("{from}->{to}"));
                        } else {
                            out.replace_range(link.target_range.clone(), to);
                        }
                    }
                    Item::Include { target, range } => {
                        if let Some(to) = renames.get(target) {
                            out.replace_range(range.clone(), to);
                        }
                    }
                    Item::Conditional(_, yes, no) => {
                        visit(no, renames, out);
                        visit(yes, renames, out);
                    }
                    _ => (),
                }
            }
        }
        let mut result = body.to_owned();
        if let Some(items) = self.passages.get(passage) {
            visit(items, renames, &mut result);
        }
        result
    }
}
