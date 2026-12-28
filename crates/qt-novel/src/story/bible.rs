//! A read-only projection of one notebook revision. Edits patch only the
//! selected fields in the original JSON, including for hand-written notebooks.
use super::*;
use anyhow::ensure;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    #[default]
    Proposed,
    Approved,
    Rejected,
}

impl Standing {
    pub fn label(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Deserialize)]
pub struct BibleEntry {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sources: Vec<Evidence>,
}

#[derive(Deserialize)]
pub struct Evidence {
    pub scene: String,
    #[serde(default)]
    pub quote: String,
}

#[derive(Deserialize)]
pub struct Relationship {
    pub from: String,
    pub label: String,
    pub to: String,
    #[serde(default)]
    pub state: Standing,
    #[serde(default)]
    pub sources: Vec<Evidence>,
}

pub struct Bible {
    original: String,
    pub entries: BTreeMap<String, BibleEntry>,
    pub links: Vec<Relationship>,
    pub facts: Vec<(Option<String>, String)>,
}

pub enum BibleChange {
    Entry {
        id: String,
        name: String,
        description: String,
    },
    Link {
        index: usize,
        from: String,
        label: String,
        to: String,
    },
    Review {
        index: usize,
        state: Standing,
    },
}

impl Bible {
    pub fn parse(original: String) -> Result<Self> {
        let mut data: Value = serde_json::from_str(&original)?;
        ensure!(data.is_object(), "Expected a story notebook");
        entities::resolve(&mut data, None)?;
        let entries = entities::entity_map(&data)?
            .into_iter()
            .map(|(id, value)| {
                Ok((
                    id.to_owned(),
                    serde_json::from_value::<BibleEntry>(value.clone())?,
                ))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        let links: Vec<Relationship> = match data.get("relationships") {
            Some(value) => {
                serde_json::from_value(value.clone()).context("Invalid relationships")?
            }
            None => Vec::new(),
        };
        for link in &links {
            ensure!(
                entries.contains_key(&link.from) && entries.contains_key(&link.to),
                "Unknown endpoint in {} → {}",
                link.from,
                link.to
            );
            ensure!(
                !link.label.trim().is_empty(),
                "Expected a relationship label"
            );
        }
        let facts = array(&data, "notes")
            .iter()
            .map(|note| {
                (
                    note["subject_id"].as_str().map(str::to_owned),
                    fact_detail(note),
                )
            })
            .collect();
        Ok(Self {
            original,
            entries,
            links,
            facts,
        })
    }

    pub fn original(&self) -> &str {
        &self.original
    }

    /// Array positions identify links only within this exact revision. The caller
    /// must compare original() against disk before committing the edited text.
    pub fn changed(&self, change: BibleChange) -> Result<String> {
        let mut data: Value = serde_json::from_str(&self.original)?;
        match change {
            BibleChange::Entry {
                id,
                name,
                description,
            } => {
                ensure!(!name.trim().is_empty(), "Enter a name");
                let record = data["entities"]
                    .as_array_mut()
                    .context("Missing entries")?
                    .iter_mut()
                    .find(|entry| entry["id"] == id)
                    .context("Unknown entry")?;
                record["name"] = json!(name.trim());
                record["description"] = json!(description.trim());
            }
            BibleChange::Link {
                index,
                from,
                label,
                to,
            } => {
                let link = self.links.get(index).context("Unknown relationship")?;
                let (from, to) = (entities::bare_id(&from), entities::bare_id(&to));
                ensure!(
                    self.entries.contains_key(from) && self.entries.contains_key(to),
                    "Use existing entry IDs"
                );
                let label = label.trim();
                ensure!(!label.is_empty(), "Enter a relationship");
                if (from, label, to) == (&link.from, &link.label, &link.to) {
                    return Ok(self.original.clone());
                }
                let record = &mut data["relationships"][index];
                record["from"] = json!(from);
                record["to"] = json!(to);
                record["label"] = json!(label);
                record["state"] = json!(Standing::Proposed.label());
            }
            BibleChange::Review { index, state } => {
                let link = self.links.get(index).context("Unknown relationship")?;
                ensure!(
                    link.state == Standing::Proposed || state == Standing::Proposed,
                    "Reopen the relationship before reviewing it again"
                );
                data["relationships"][index]["state"] = json!(state.label());
            }
        }
        Ok(serde_json::to_string_pretty(&data)?)
    }
}
