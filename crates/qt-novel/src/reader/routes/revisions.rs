//! Only traversed rules are pinned. A checkpoint never supplies executable
//! effects. Current graph validation and eligibility remain authoritative.
use super::*;
use crate::writer_profile::digest;

#[derive(Debug)]
pub(crate) struct Revisions {
    pub(super) entry: String,
    choices: BTreeMap<String, BTreeMap<String, String>>,
    conditions: String,
}

impl Revisions {
    pub(crate) fn build(graph: &StoryStructure) -> Result<Self> {
        // Preserve the exact v1 digest for graphs without relevant item labels.
        // A change in the meaning or display name of a traversed item requires
        // the reader to review that checkpoint again.
        let pin = |base: String, ids: Vec<&String>| -> Result<String> {
            let items = ids
                .into_iter()
                .filter_map(|id| graph.inventory_items.get_key_value(id))
                .collect::<BTreeMap<_, _>>();
            if items.is_empty() {
                Ok(digest(&base))
            } else {
                Ok(digest(&serde_json::to_string(&(
                    "inventory-v1",
                    base,
                    items,
                ))?))
            }
        };
        let arrivals = graph
            .discoveries
            .iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(scene, ids)| Ok((scene.as_str(), digest(&serde_json::to_string(ids)?))))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut choices = BTreeMap::new();
        let mut condition_choices = BTreeMap::new();
        for (from, links) in &graph.choices {
            let mut revisions = BTreeMap::new();
            let mut condition_revisions = BTreeMap::new();
            for link in links {
                let rules = (
                    "choice-v1",
                    from,
                    &link.label,
                    &link.to,
                    &link.requires,
                    &link.rules,
                    arrivals.get(link.to.as_str()),
                );
                let ids = link
                    .requires
                    .iter()
                    .chain(&link.rules.forbids)
                    .chain(&link.rules.grant)
                    .chain(&link.rules.remove)
                    .chain(graph.discoveries.get(&link.to).into_iter().flatten())
                    .collect();
                let base = serde_json::to_string(&rules)?;
                condition_revisions.insert(link.label.clone(), digest(&base));
                revisions.insert(link.label.clone(), pin(base, ids)?);
            }
            choices.insert(from.clone(), revisions);
            condition_choices.insert(from.clone(), condition_revisions);
        }
        let entry_base = serde_json::to_string(&(
            "entry-v1",
            &graph.entry,
            graph.entry.as_deref().and_then(|id| arrivals.get(id)),
        ))?;
        let condition_entry = digest(&entry_base);
        let entry = pin(
            entry_base,
            graph
                .entry
                .as_ref()
                .and_then(|id| graph.discoveries.get(id))
                .into_iter()
                .flatten()
                .collect(),
        )?;
        // Item labels affect checkpoint display, while prose variants depend
        // only on the underlying rules. Retain their original condition hash.
        let conditions = digest(&serde_json::to_string(&(
            condition_entry,
            condition_choices,
        ))?);
        Ok(Self {
            entry,
            choices,
            conditions,
        })
    }

    /// Any change to eligibility, destination or arrival state can put a new
    /// path through a reviewed passage. Display order and editor metadata
    /// do not affect that decision.
    pub(crate) fn conditions(&self) -> Result<String> {
        Ok(self.conditions.clone())
    }

    pub(super) fn choice(&self, from: &str, label: &str) -> Option<&String> {
        self.choices.get(from)?.get(label)
    }
}
