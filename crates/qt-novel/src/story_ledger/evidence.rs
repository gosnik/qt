//! Author-only references. Audience projections receive the approved value,
//! never the descriptions, endpoints or quotations used to validate it.
use super::*;
use crate::{story::entity_map, story_context};
use serde_json::Value;

pub(super) const NOTES: &str = "story/notes.json";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Reference {
    Entity(String),
    Relationship {
        from: String,
        label: String,
        to: String,
    },
}

impl Reference {
    pub fn label(&self) -> String {
        match self {
            Self::Entity(id) => format!("@{id}"),
            Self::Relationship { from, label, to } => format!("@{from} · {label} → @{to}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    pub reference: Reference,
    pub revision: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Catalog {
    pub entries: BTreeMap<Reference, String>,
    pub characters: BTreeMap<String, String>,
}

impl Catalog {
    pub fn load(root: &Path) -> Result<Self> {
        let Some(raw) = story_context::read(root, Path::new(NOTES))? else {
            return Ok(Self::default());
        };
        let data: Value = serde_json::from_str(&raw)?;
        ensure!(data.is_object(), "Expected a story notebook");
        let entities = entity_map(&data)?;
        let mut catalog = Self::default();
        for (&id, entry) in &entities {
            if entry["kind"] == "character" {
                catalog
                    .characters
                    .insert(id.into(), entry["name"].as_str().unwrap_or_default().into());
            }
            catalog
                .entries
                .insert(Reference::Entity(id.into()), digest(&entry.to_string()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for link in data["relationships"].as_array().into_iter().flatten() {
            let (Some(from), Some(to), Some(label)) = (
                link["from"].as_str(),
                link["to"].as_str(),
                link["label"].as_str(),
            ) else {
                continue;
            };
            if label.trim().is_empty() || label.len() > 256 {
                continue;
            }
            let reference = Reference::Relationship {
                from: from.into(),
                label: label.into(),
                to: to.into(),
            };
            // A duplicate triple cannot identify which relationship was reviewed.
            if !seen.insert(reference.clone()) {
                catalog.entries.remove(&reference);
                continue;
            }
            if link["state"] != "approved" {
                continue;
            }
            let (Some(a), Some(b)) = (
                catalog.entries.get(&Reference::Entity(from.into())),
                catalog.entries.get(&Reference::Entity(to.into())),
            ) else {
                continue;
            };
            let revision = digest(&serde_json::to_string(&(link, a, b))?);
            catalog.entries.insert(reference, revision);
        }
        Ok(catalog)
    }

    pub fn pins(&self, audience: &Audience, evidence: Option<Reference>) -> Result<Vec<Pin>> {
        let mut refs = std::collections::BTreeSet::from_iter(evidence);
        match audience {
            Audience::Character(view) if !self.characters.is_empty() || view.starts_with('@') => {
                // Notebook queries distinguish @id from a case-insensitive name.
                // Never let a stable ID pick up another character's namesake facts.
                let id = view
                    .strip_prefix('@')
                    .context("Choose a character by @ID.")?;
                ensure!(
                    self.characters.contains_key(id),
                    "Choose an existing character ID."
                );
                refs.insert(Reference::Entity(id.into()));
            }
            Audience::Narrator(view) if view.starts_with('@') => {
                let id = &view[1..];
                ensure!(
                    self.characters.contains_key(id),
                    "Choose an existing narrator ID."
                );
                refs.insert(Reference::Entity(id.into()));
            }
            _ => {}
        }
        refs.into_iter()
            .map(|reference| {
                let revision = self
                    .entries
                    .get(&reference)
                    .context("Story-bible evidence unavailable. Reload memory.")?
                    .clone();
                Ok(Pin {
                    reference,
                    revision,
                })
            })
            .collect()
    }
    pub fn current(&self, pins: &[Pin]) -> bool {
        pins.iter()
            .all(|p| self.entries.get(&p.reference) == Some(&p.revision))
    }
}
