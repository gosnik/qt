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
    pub confirmed_aliases: Vec<String>,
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

/// A single approved fact known by a character at a manuscript boundary.
/// `sources` contains only scene IDs visible at that boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeFact {
    pub text: String,
    pub learned: String,
    pub sources: Vec<String>,
}

pub enum BibleChange {
    Profile {
        id: String,
        name: String,
        description: String,
        confirmed_aliases: Vec<String>,
    },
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
    LinkLabel {
        index: usize,
        label: String,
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

    /// Show questions still open at the inclusive scene boundary.
    pub fn open_threads(&self, book: &Book, through: &str) -> Result<Vec<String>> {
        let scenes = visible_scenes(book, Some(through))?;
        let data: Value = serde_json::from_str(self.original())?;
        Ok(visible_records(&array(&data, "threads"), &scenes)
            .iter()
            .filter(|item| state(item) == "open")
            .map(|item| text(item, "title"))
            .filter(|title| !title.is_empty())
            .collect())
    }

    /// Return only the established facts that this exact character has learned
    /// by the inclusive scene boundary. Names are deliberately not resolved:
    /// callers must use the stable character entity ID.
    pub fn knowledge(
        &self,
        book: &Book,
        character_id: &str,
        through: &str,
    ) -> Result<Vec<KnowledgeFact>> {
        let character = self
            .entries
            .get(character_id)
            .with_context(|| format!("Unknown character `{character_id}`"))?;
        ensure!(
            character.kind == "character",
            "{character_id} is not a character"
        );

        let scenes = visible_scenes(book, Some(through))?;
        let ids: Vec<_> = scenes.iter().map(|scene| scene.id.as_str()).collect();
        let mut data: Value = serde_json::from_str(&self.original)?;
        entities::resolve(&mut data, Some(&scenes))?;
        let facts = visible_records(&array(&data, "notes"), &scenes);
        let query = format!("@{character_id}");

        Ok(facts
            .iter()
            .filter(|note| state(note) == "approved")
            .filter_map(|note| {
                let learned = ids[learned_at(note, &query, &ids)?].to_owned();
                Some(KnowledgeFact {
                    text: label(note),
                    learned,
                    sources: sources(note),
                })
            })
            .collect())
    }

    /// Array positions identify links only within this exact revision. The caller
    /// must compare original() against disk before committing the edited text.
    pub fn changed(&self, change: BibleChange) -> Result<String> {
        let mut data: Value = serde_json::from_str(&self.original)?;
        match change {
            BibleChange::Profile {
                id,
                name,
                description,
                confirmed_aliases,
            } => {
                let record = patch_profile(&mut data, &id, &name, &description)?;
                let mut aliases = Vec::new();
                for alias in &confirmed_aliases {
                    let alias = alias.trim();
                    if alias.is_empty() {
                        continue;
                    }
                    ensure!(
                        valid_alias(alias),
                        "Use one alias per line without an @ prefix"
                    );
                    if !aliases.contains(&alias) {
                        aliases.push(alias);
                    }
                }
                if aliases.is_empty() {
                    record
                        .as_object_mut()
                        .context("Missing entry")?
                        .remove("confirmed_aliases");
                } else {
                    record["confirmed_aliases"] = json!(aliases);
                }
            }
            BibleChange::Entry {
                id,
                name,
                description,
            } => {
                patch_profile(&mut data, &id, &name, &description)?;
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
            BibleChange::LinkLabel { index, label } => {
                let link = self.links.get(index).context("Unknown relationship")?;
                let label = label.trim();
                ensure!(!label.is_empty(), "Enter a relationship");
                if label == link.label {
                    return Ok(self.original.clone());
                }
                let record = &mut data["relationships"][index];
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

fn patch_profile<'a>(
    data: &'a mut Value,
    id: &str,
    name: &str,
    description: &str,
) -> Result<&'a mut Value> {
    ensure!(!name.trim().is_empty(), "Enter a name");
    let record = data["entities"]
        .as_array_mut()
        .context("Missing entries")?
        .iter_mut()
        .find(|entry| entry["id"] == id)
        .context("Unknown entry")?;
    record["name"] = json!(name.trim());
    record["description"] = json!(description.trim());
    Ok(record)
}

pub(super) fn valid_alias(alias: &str) -> bool {
    !alias.is_empty() && !alias.starts_with('@') && !alias.contains(['\r', '\n'])
}

#[cfg(test)]
mod relationship_tests {
    use super::*;

    #[test]
    fn label_edit_preserves_relationship_evidence_and_route_fields() {
        let original = json!({
            "entities": [
                {"id":"kit", "name":"Kit", "kind":"character"},
                {"id":"ada", "name":"Ada", "kind":"character"}
            ],
            "relationships": [
                {"from":"kit", "to":"ada", "label":"trusts", "state":"approved",
                 "sources":[{"scene":"scene-001", "quote":"Trust me"}],
                 "route":"north", "condition":{"flag":"open"}},
                {"from":"ada", "to":"kit", "label":"knows", "state":"approved"}
            ]
        });
        let bible = Bible::parse(original.to_string()).unwrap();
        let updated = bible
            .changed(BibleChange::LinkLabel {
                index: 0,
                label: "  respects  ".into(),
            })
            .unwrap();
        let actual: Value = serde_json::from_str(&updated).unwrap();
        let mut expected = original;
        expected["relationships"][0]["label"] = json!("respects");
        expected["relationships"][0]["state"] = json!("proposed");
        assert_eq!(actual, expected);
        assert!(
            bible
                .changed(BibleChange::LinkLabel {
                    index: 9,
                    label: "x".into()
                })
                .is_err()
        );
        assert!(
            bible
                .changed(BibleChange::LinkLabel {
                    index: 0,
                    label: " ".into()
                })
                .is_err()
        );
    }
}
