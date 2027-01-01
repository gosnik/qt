//! Optional private author guidance. Only the deterministic graph constraints
//! are checked. This store is never part of a ReaderPage or review prompt.
use super::*;
use crate::{
    RouteEffect,
    book::{atomic_write, ensure_no_symlink_components},
    writer_profile::digest,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::PathBuf};

pub(crate) const CONTRACT_FILE: &str = ".qt/novelist/passage-contracts.json";
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PassageContract {
    pub pov: String,
    pub objective: String,
    pub tone: String,
    pub requires: BTreeSet<String>,
    pub forbids: BTreeSet<String>,
    pub outcomes: BTreeSet<String>,
    pub choices: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub emotions: Vec<EmotionRule>,
}

/// Private, author-declared state for a named character. An empty entry or
/// exit leaves that side unconstrained or unchanged, respectively.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmotionRule {
    pub character: String,
    pub entry: String,
    pub exit: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EmotionCheck {
    pub character: String,
    pub expected: String,
    pub actual: Option<String>,
    pub from_visit: Option<usize>,
    pub exit: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ContractCheck {
    pub visit: usize,
    pub has_rules: bool,
    /// Last effective change on this path for each failing flag.
    pub evidence: Vec<String>,
    pub missing: Vec<String>,
    pub forbidden: Vec<String>,
    pub unmet: Vec<String>,
    pub unavailable: Vec<String>,
    pub emotions: Vec<EmotionCheck>,
}

/// State is derived only from explicit exits on this particular path.
#[derive(Default)]
pub(super) struct EmotionTrace(BTreeMap<String, (String, usize)>);

impl EmotionTrace {
    pub(super) fn visit(
        &mut self,
        visit: usize,
        contract: Option<&PassageContract>,
        budget: &mut usize,
    ) -> Result<Vec<EmotionCheck>> {
        let mut checks = Vec::new();
        let Some(contract) = contract else {
            return Ok(checks);
        };
        for rule in &contract.emotions {
            let key = rule.character.to_lowercase();
            let prior = self.0.get(&key);
            let bytes = rule.character.len()
                + rule.entry.len()
                + rule.exit.len()
                + prior.map_or(0, |(state, _)| state.len())
                + 48;
            *budget = budget
                .checked_sub(bytes)
                .context("Emotion evidence exceeds the route limit.")?;
            checks.push(EmotionCheck {
                character: rule.character.clone(),
                expected: rule.entry.clone(),
                actual: prior.map(|(state, _)| state.clone()),
                from_visit: prior.map(|(_, visit)| *visit),
                exit: rule.exit.clone(),
            });
            if !rule.exit.is_empty() {
                ensure!(
                    self.0.contains_key(&key) || self.0.len() < 128,
                    "Emotion tracking is limited to 128 characters per route."
                );
                self.0.insert(key, (rule.exit.clone(), visit));
            }
        }
        Ok(checks)
    }
}

struct Acquisition {
    visit: usize,
    discovery: bool,
    lost: Option<usize>,
    previous_loss: Option<usize>,
}

/// A loss keeps its acquisition as evidence. Regaining starts a new span.
#[derive(Default)]
pub(super) struct FlagTrace<'a>(BTreeMap<&'a str, Acquisition>);

impl<'a> FlagTrace<'a> {
    pub(super) fn record(&mut self, visit: usize, effect: RouteEffect<'a>) {
        match effect {
            RouteEffect::Granted(id) | RouteEffect::Discovered(id) => {
                let previous_loss = self
                    .0
                    .get(id)
                    .and_then(|span| span.lost.or(span.previous_loss));
                self.0.insert(
                    id,
                    Acquisition {
                        visit,
                        discovery: matches!(effect, RouteEffect::Discovered(_)),
                        lost: None,
                        previous_loss,
                    },
                );
            }
            RouteEffect::Removed(id) => {
                if let Some(span) = self.0.get_mut(id) {
                    span.lost = Some(visit);
                }
            }
            RouteEffect::Relationship { .. } | RouteEffect::Counter { .. } => {}
        }
    }
}

impl ContractCheck {
    pub fn satisfied(&self) -> bool {
        self.missing.is_empty()
            && self.forbidden.is_empty()
            && self.unmet.is_empty()
            && self.unavailable.is_empty()
            && self
                .emotions
                .iter()
                .all(|e| e.expected.is_empty() || e.actual.as_ref() == Some(&e.expected))
    }
}

#[derive(Debug)]
pub struct ContractReview {
    pub contract: Option<PassageContract>,
    pub checks: Vec<ContractCheck>,
    pin: ContractPin,
}

impl ContractReview {
    pub fn pin(&self) -> ContractPin {
        self.pin.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractPin {
    root: PathBuf,
    scene: String,
    revision: Option<String>,
    source: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Contracts {
    schema: u32,
    revision: u64,
    scenes: BTreeMap<String, PassageContract>,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

impl PassageContract {
    fn normalize(&mut self) {
        for rule in &mut self.emotions {
            rule.character = rule.character.trim().to_owned();
            rule.entry = rule.entry.trim().to_owned();
            rule.exit = rule.exit.trim().to_owned();
        }
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.pov.len() <= 256 && self.tone.len() <= 512 && self.objective.len() <= 4096,
            "Shorten the POV, tone or objective."
        );
        ensure!(
            self.requires.len() + self.forbids.len() + self.outcomes.len() + self.choices.len()
                <= 64,
            "Use at most 64 expectations per scene."
        );
        ensure!(
            self.requires
                .iter()
                .chain(&self.forbids)
                .chain(&self.outcomes)
                .all(|s| identifier(s)),
            "Use short flag IDs with letters, digits, underscores or hyphens."
        );
        ensure!(
            self.forbids.is_disjoint(&self.requires) && self.forbids.is_disjoint(&self.outcomes),
            "A forbidden discovery cannot also be required."
        );
        ensure!(
            self.choices.iter().all(|s| !s.is_empty()
                && s.trim() == s
                && s.len() <= 512
                && !s.contains(['\n', '\r'])),
            "Use one choice label per line, up to 512 bytes each."
        );
        ensure!(
            self.emotions.len() <= 16,
            "Use at most 16 character emotion rules per scene."
        );
        let mut characters = BTreeSet::new();
        for rule in &self.emotions {
            ensure!(
                !rule.character.is_empty()
                    && [&rule.character, &rule.entry, &rule.exit]
                        .iter()
                        .all(|s| s.trim() == s.as_str()
                            && s.chars().count() <= 128
                            && !s.chars().any(char::is_control))
                    && (!rule.entry.is_empty() || !rule.exit.is_empty()),
                "Use a character and an entry or exit state, each up to 128 characters."
            );
            ensure!(
                characters.insert(rule.character.to_lowercase()),
                "Duplicate character emotion rule for {}.",
                rule.character
            );
        }
        ensure!(
            !self.pov.trim().is_empty()
                || !self.objective.trim().is_empty()
                || !self.tone.trim().is_empty()
                || !self.requires.is_empty()
                || !self.forbids.is_empty()
                || !self.outcomes.is_empty()
                || !self.choices.is_empty()
                || !self.emotions.is_empty(),
            "Add guidance or a rule, or remove this contract."
        );
        Ok(())
    }

    /// Only discoveries newly learned on this arrival are excluded from
    /// entry requirements. Incoming grants count, as do earlier discoveries.
    pub(super) fn check_visit(
        &self,
        visit: usize,
        flags: &BTreeSet<&str>,
        trace: &FlagTrace,
        items: Option<&BTreeMap<String, String>>,
        offered: &BTreeSet<&str>,
        budget: &mut usize,
    ) -> Result<ContractCheck> {
        let absent = |set: &BTreeSet<&str>, wanted: &BTreeSet<String>| {
            wanted
                .iter()
                .filter(|v| !set.contains(v.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut check = ContractCheck {
            evidence: Vec::new(),
            visit,
            has_rules: !self.requires.is_empty()
                || !self.forbids.is_empty()
                || !self.outcomes.is_empty()
                || !self.choices.is_empty()
                || !self.emotions.is_empty(),
            missing: self
                .requires
                .iter()
                .filter(|v| {
                    !flags.contains(v.as_str())
                        || trace
                            .0
                            .get(v.as_str())
                            .is_some_and(|span| span.discovery && span.visit == visit)
                })
                .cloned()
                .collect(),
            forbidden: self
                .forbids
                .iter()
                .filter(|v| flags.contains(v.as_str()))
                .cloned()
                .collect(),
            unmet: absent(flags, &self.outcomes),
            unavailable: absent(offered, &self.choices),
            emotions: Vec::new(),
        };
        for item in check
            .missing
            .iter()
            .chain(&check.forbidden)
            .chain(&check.unmet)
            .chain(&check.unavailable)
        {
            *budget = budget
                .checked_sub(item.len() + 24)
                .context("Contract evidence exceeds 2 MiB. Use a shorter route.")?;
        }

        for id in check
            .missing
            .iter()
            .chain(&check.forbidden)
            .chain(&check.unmet)
            .collect::<BTreeSet<_>>()
        {
            let named = items.and_then(|items| items.get(id.as_str()));
            let subject = named.map_or_else(|| id.to_string(), |name| format!("{name} ({id})"));
            let evidence = match trace.0.get(id.as_str()) {
                Some(span) => {
                    let op = if span.discovery {
                        "discovered"
                    } else {
                        "gained"
                    };
                    let mut line = if let Some(previous) =
                        span.previous_loss.filter(|_| named.is_some())
                    {
                        format!(
                            "{subject} · reacquired at visit {}, previously lost at visit {previous}",
                            span.visit
                        )
                    } else {
                        format!("{subject} · {op} at visit {}", span.visit)
                    };
                    if let Some(at) = span.lost {
                        line.push_str(&format!(", lost at visit {at}"));
                    }
                    line
                }
                None => format!("{subject} · never gained on this path through visit {visit}"),
            };
            *budget = budget
                .checked_sub(evidence.len() + 24)
                .context("Contract evidence exceeds 2 MiB. Use a shorter route.")?;
            check.evidence.push(evidence);
        }
        Ok(check)
    }

    pub(super) fn checks(
        &self,
        reader: &Reader,
        route: &ReadingRoute,
        contracts: &BTreeMap<String, PassageContract>,
    ) -> Result<Vec<ContractCheck>> {
        let mut flags = BTreeSet::new();
        let mut trace = FlagTrace::default();
        let mut checks = Vec::new();
        let mut budget = 2 * 1024 * 1024usize;
        let mut emotions = EmotionTrace::default();
        let track_emotions = contracts.values().any(|c| !c.emotions.is_empty());
        ensure!(
            !track_emotions || route.len_steps() < 4096,
            "Emotion tracking is limited to 4,096 visits."
        );
        for (i, visit) in route.history(reader)?.iter().enumerate() {
            let emotion_checks = if track_emotions {
                emotions.visit(i + 1, contracts.get(visit.scene), &mut budget)?
            } else {
                Vec::new()
            };
            for effect in &visit.effects {
                trace.record(i + 1, *effect);
                match *effect {
                    RouteEffect::Granted(id) | RouteEffect::Discovered(id) => {
                        flags.insert(id);
                    }
                    RouteEffect::Removed(id) => {
                        flags.remove(id);
                    }
                    RouteEffect::Relationship { .. } | RouteEffect::Counter { .. } => {}
                }
            }
            if visit.scene == route.current() {
                let offered = visit.offered.iter().map(|c| c.label).collect();
                let mut check = self.check_visit(
                    i + 1,
                    &flags,
                    &trace,
                    reader
                        .structure
                        .as_ref()
                        .map(|graph| &graph.inventory_items),
                    &offered,
                    &mut budget,
                )?;
                check.emotions = emotion_checks;
                checks.push(check);
            }
        }
        Ok(checks)
    }
}

pub(super) fn all(root: &Path) -> Result<BTreeMap<String, PassageContract>> {
    Ok(load(root)?.0.scenes)
}

fn decode(bytes: &[u8]) -> Result<Contracts> {
    ensure!(bytes.len() <= MAX_BYTES, "Passage contracts exceed 2 MiB.");
    let data: Contracts = serde_json::from_slice(bytes).context("Reading passage contracts")?;
    ensure!(data.schema == 1, "Unsupported passage contract format.");
    for (id, c) in &data.scenes {
        ensure!(identifier(id), "Invalid contract scene ID.");
        c.validate()?;
    }
    Ok(data)
}

pub(crate) fn validate_contracts(bytes: &[u8]) -> Result<()> {
    decode(bytes).map(drop)
}

fn load(root: &Path) -> Result<(Contracts, Option<String>)> {
    let path = root.join(CONTRACT_FILE);
    ensure_no_symlink_components(&path)?;
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((
            Contracts {
                schema: 1,
                revision: 0,
                scenes: BTreeMap::new(),
            },
            None,
        )),
        Err(e) => Err(e.into()),
        Ok(m) => {
            ensure!(
                m.is_file() && m.len() <= MAX_BYTES as u64,
                "Expected a regular passage contract file up to 2 MiB."
            );
            let text = fs::read_to_string(path)?;
            Ok((decode(text.as_bytes())?, Some(digest(&text))))
        }
    }
}

impl Reader {
    pub fn passage_contract(&self, root: &Path, route: &ReadingRoute) -> Result<ContractReview> {
        Self::with_snapshot_lock(root, || self.contract_operation(root, route, None))
    }

    pub fn save_passage_contract(
        &self,
        root: &Path,
        route: &ReadingRoute,
        pin: &ContractPin,
        draft: Option<PassageContract>,
    ) -> Result<ContractReview> {
        crate::with_book_lock(root, |root| {
            self.contract_operation(root, route, Some((pin, draft)))
        })
    }

    fn contract_operation(
        &self,
        root: &Path,
        route: &ReadingRoute,
        change: Option<(&ContractPin, Option<PassageContract>)>,
    ) -> Result<ContractReview> {
        let fresh = Self::read_snapshot(root)?;
        let scene = route.current();
        ensure!(
            self.book == fresh.book
                && self.structure == fresh.structure
                && self.prose == fresh.prose,
            "Manuscript changed. Restart preview."
        );
        route.validate(&fresh)?;
        let (mut data, revision) = load(root)?;
        let mut pin = ContractPin {
            root: root.to_owned(),
            scene: scene.to_owned(),
            revision,
            source: digest(&serde_json::to_string(&(
                &fresh.book,
                &fresh.structure,
                fresh.prose.get(scene),
            ))?),
        };
        let saving = change.is_some();
        if let Some((expected, draft)) = change {
            ensure!(
                *expected == pin,
                "Passage contract or scene changed. Reload before saving."
            );
            if let Some(mut contract) = draft {
                contract.normalize();
                contract.validate()?;
                data.scenes.insert(scene.to_owned(), contract);
            } else {
                ensure!(
                    data.scenes.remove(scene).is_some(),
                    "No passage contract to remove."
                );
            }
        }
        let contract = data.scenes.get(scene).cloned();
        let checks = contract
            .as_ref()
            .map(|c| c.checks(&fresh, route, &data.scenes))
            .transpose()?
            .unwrap_or_default();
        if saving {
            data.revision = data
                .revision
                .checked_add(1)
                .context("Contract revision exhausted")?;
            let text = serde_json::to_string_pretty(&data)?;
            validate_contracts(text.as_bytes())?;
            atomic_write(&root.join(CONTRACT_FILE), text.as_bytes())?;
            pin.revision = Some(digest(&text));
        }
        Ok(ContractReview {
            contract,
            checks,
            pin,
        })
    }
}
