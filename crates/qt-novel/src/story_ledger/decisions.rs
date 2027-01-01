//! Versioned reader decisions for derived material. A proposal number alone
//! can be reused after restoring a snapshot and continuing along another path.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRef {
    pub id: usize,
    pub revision: String,
}

pub struct Decision {
    pub reference: DecisionRef,
    pub property: String,
    pub value: String,
    pub reveal: usize,
    previous: Option<usize>,
    source: PathBuf,
    own_reveal: PathBuf,
    notebook: bool,
}

#[derive(Default)]
pub struct Decisions(BTreeMap<usize, Decision>);

fn reference(
    ledger: &Ledger,
    id: usize,
    approval: usize,
    previous: Option<&DecisionRef>,
) -> Result<DecisionRef> {
    Ok(DecisionRef {
        id,
        revision: digest(&serde_json::to_string(&(
            &ledger.events[id - 1],
            &ledger.events[approval - 1],
            approval,
            previous,
        ))?),
    })
}

// Look up the exact former approval, even if an ancestor was subsequently
// undone and approved again. An ID reused in another history is insufficient.
fn verify_history(ledger: &Ledger, refs: &[DecisionRef]) -> Result<()> {
    let mut pending: BTreeSet<_> = refs.iter().cloned().collect();
    let mut needed = BTreeSet::new();
    for r in refs {
        let mut next = Some(r.id);
        while let Some(id) = next {
            if !needed.insert(id) {
                break;
            }
            let Some(Event {
                action: Action::Stage(p),
                ..
            }) = id.checked_sub(1).and_then(|i| ledger.events.get(i))
            else {
                anyhow::bail!("Missing original approval history.");
            };
            next = p.previous;
        }
    }
    let mut approvals = BTreeMap::new();
    let mut budget = 65536usize;
    for (index, event) in ledger.events.iter().enumerate() {
        let Action::Decide { id, status } = &event.action else {
            continue;
        };
        if !needed.contains(id) {
            continue;
        }
        if *status != Status::Approved {
            approvals.remove(id);
            continue;
        }
        approvals.insert(*id, index + 1);
        let mut available = BTreeMap::new();
        for &key in &needed {
            budget = budget
                .checked_sub(1)
                .context("Approval history too large to verify.")?;
            let Some(&approval) = approvals.get(&key) else {
                continue;
            };
            let Action::Stage(p) = &ledger.events[key - 1].action else {
                continue;
            };
            let parent = p.previous.and_then(|i| available.get(&i));
            if p.previous.is_some() && parent.is_none() {
                continue;
            }
            let r = reference(ledger, key, approval, parent)?;
            pending.remove(&r);
            available.insert(key, r);
        }
        if pending.is_empty() {
            return Ok(());
        }
    }
    anyhow::bail!("Original decision revision unavailable. Review this as a new entry.")
}

impl Decisions {
    // A dismissed proposal still defines the earliest disclosure of
    // material derived from it. Include the whole predecessor chain.
    pub(crate) fn check_replacement_scope(
        root: &Path,
        old: &[DecisionRef],
        new: &[DecisionRef],
    ) -> Result<()> {
        if old.is_empty() {
            return Ok(());
        }
        let ledger = read(root)?;
        verify_history(&ledger, old)?;
        let mut limits = BTreeMap::new();
        for item in ledger.replay()? {
            let p = &item.proposal;
            let (reveal, day) = p
                .previous
                .and_then(|id| limits.get(&id).copied())
                .unwrap_or((0usize, i32::MIN));
            limits.insert(
                item.id,
                (reveal.max(p.reveal_position), day.max(p.change.day)),
            );
        }
        let bounds = |references: &[DecisionRef]| -> Result<(usize, i32)> {
            let mut result = (0usize, i32::MIN);
            for r in references {
                let (reveal, day) = limits
                    .get(&r.id)
                    .context("Missing prior decision. Review this as a new entry.")?;
                result.0 = result.0.max(*reveal);
                result.1 = result.1.max(*day);
            }
            Ok(result)
        };
        let before = bounds(old)?;
        let after = bounds(new)?;
        ensure!(
            after.0 >= before.0 && after.1 >= before.1,
            "Replacement decisions would disclose this entry earlier."
        );
        Ok(())
    }

    /// Author view, including decisions revealed later in the manuscript.
    pub fn load(root: &Path, book: &Book) -> Result<Self> {
        crate::Reader::with_snapshot_lock(root, || {
            check_book(root, book)?;
            Self::at(root, book, book.scenes.len(), i32::MAX)
        })
    }

    pub(crate) fn at(root: &Path, book: &Book, count: usize, day: i32) -> Result<Self> {
        let ledger = read(root)?;
        let items = ledger.scoped(root, book, &Audience::Reader, count, day)?;
        Self::from_items(&ledger, book, &items)
    }

    pub(super) fn from_items(ledger: &Ledger, book: &Book, items: &[Item]) -> Result<Self> {
        let mut index = Self::default();
        for item in items.iter().filter(|item| {
            item.status == Status::Approved
                && !item.stale
                && item.proposal.change.audience == Audience::Reader
        }) {
            let p = &item.proposal;
            let previous = p
                .previous
                .map(|id| index.0.get(&id).context("Missing earlier decision"))
                .transpose()?;
            index.0.insert(
                item.id,
                Decision {
                    reference: reference(
                        ledger,
                        item.id,
                        item.decision,
                        previous.map(|d| &d.reference),
                    )?,
                    property: p.change.property.clone(),
                    value: p.change.value.clone(),
                    reveal: previous.map_or(p.reveal_position, |d| d.reveal.max(p.reveal_position)),
                    previous: p.previous,
                    source: book.scenes[p.source_position].path(),
                    own_reveal: book.scenes[p.reveal_position].path(),
                    notebook: !p.pins.is_empty(),
                },
            );
        }
        Ok(index)
    }

    pub fn choices(&self) -> impl Iterator<Item = &Decision> {
        self.0.values()
    }

    pub fn resolve(&self, dependency: &DecisionRef) -> Option<&Decision> {
        self.0
            .get(&dependency.id)
            .filter(|decision| &decision.reference == dependency)
    }

    // Walk shared ancestors only once for the selected context sections.
    pub(crate) fn sources(&self, refs: &BTreeSet<DecisionRef>) -> Result<BTreeSet<PathBuf>> {
        let mut paths = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for reference in refs {
            let mut decision = self.resolve(reference).context("Decision changed")?;
            paths.insert(FILE.into());
            while visited.insert(decision.reference.id) {
                paths.insert(decision.source.clone());
                paths.insert(decision.own_reveal.clone());
                if decision.notebook {
                    paths.insert(evidence::NOTES.into());
                }
                let Some(previous) = decision.previous else {
                    break;
                };
                decision = self.0.get(&previous).context("Missing earlier decision")?;
            }
        }
        Ok(paths)
    }
}
