//! Resolve conditional notebook evidence against the exact prose visited.
//! Eligibility is checked at disclosure and again at the selected boundary.
use super::*;
use crate::{Reader, writer_profile::digest};
use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    flag: String,
    absent: bool,
    scene: String,
    revision: String,
    alternate: bool,
    #[serde(default, deserialize_with = "read_additional")]
    additional: Option<Vec<crate::DiscoveryRequirement>>,
    #[serde(default, deserialize_with = "read_scope")]
    scope: Option<Scope>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Passage,
}

fn read_scope<'de, D>(deserializer: D) -> Result<Option<Scope>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Scope as serde::Deserialize>::deserialize(deserializer).map(Some)
}

fn read_additional<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<crate::DiscoveryRequirement>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Vec<crate::DiscoveryRequirement> as serde::Deserialize>::deserialize(deserializer).map(Some)
}

pub(super) struct Gate {
    condition: Condition,
    // When the source has two renderings, only the approved one can establish evidence.
    rendering: Option<(String, bool)>,
}

#[derive(Default)]
pub(super) struct Sources {
    revisions: BTreeMap<String, (String, Option<(String, String)>)>,
    declared: BTreeSet<String>,
}

impl Sources {
    pub(super) fn new(reader: &Reader) -> Self {
        let mut data = Self::default();
        if let Some(graph) = &reader.structure {
            data.declared.extend(
                graph
                    .discoveries
                    .values()
                    .flatten()
                    .chain(
                        graph
                            .choices
                            .values()
                            .flatten()
                            .flat_map(|c| &c.rules.grant),
                    )
                    .cloned(),
            );
        }
        data
    }
    pub(super) fn bind(&mut self, reader: &Reader, note: &Value) -> Option<Gate> {
        let condition: Condition =
            serde_json::from_value(note.get("route_condition")?.clone()).ok()?;
        let scene = &condition.scene;
        let mut seen = BTreeSet::from([condition.flag.as_str()]);
        if !self.declared.contains(&condition.flag)
            || condition.additional.as_ref().is_some_and(|items| {
                items.is_empty()
                    || items.len() > 3
                    || items.iter().any(|item| {
                        item.flag != item.flag.trim()
                            || !self.declared.contains(&item.flag)
                            || !seen.insert(item.flag.as_str())
                    })
            })
            || sources(note) != [scene.clone()]
            || reader.stale_variants.contains(scene)
            || (condition.scope == Some(Scope::Passage)
                && (note.get("reader_at").is_some_and(|v| {
                    !v.as_array()
                        .is_some_and(|a| a.iter().all(|id| id.as_str() == Some(scene.as_str())))
                }) || note.get("known_by").is_some_and(|v| {
                    !v.as_array().is_some_and(|a| {
                        a.iter()
                            .all(|k| k["scene"].as_str() == Some(scene.as_str()))
                    })
                })))
        {
            return None;
        }
        let base = reader.base_markdown(scene)?;
        let (original, alternate) = self.revisions.entry(scene.clone()).or_insert_with(|| {
            (
                digest(base),
                reader
                    .variant(scene)
                    .map(|v| (v.flag.clone(), digest(&v.markdown))),
            )
        });
        let rendering = match alternate {
            Some((flag, revision)) if condition.alternate && condition.revision == *revision => {
                Some((flag.clone(), true))
            }
            Some((flag, _)) if !condition.alternate && condition.revision == *original => {
                Some((flag.clone(), false))
            }
            None if !condition.alternate && condition.revision == *original => None,
            _ => return None,
        };
        Some(Gate {
            condition,
            rendering,
        })
    }
}

impl Gate {
    pub(super) fn passage(&self) -> bool {
        self.condition.scope == Some(Scope::Passage)
    }

    pub(super) fn active(&self, flags: &BTreeSet<&str>) -> bool {
        (flags.contains(self.condition.flag.as_str()) != self.condition.absent)
            && self.condition.additional.as_ref().is_none_or(|items| {
                items
                    .iter()
                    .all(|item| flags.contains(item.flag.as_str()) != item.absent)
            })
    }
    pub(super) fn eligible(&self, scene: &str, flags: &BTreeSet<&str>) -> bool {
        self.active(flags)
            && (!self.passage() || scene == self.condition.scene)
            && (scene != self.condition.scene
                || self
                    .rendering
                    .as_ref()
                    .is_none_or(|(flag, present)| flags.contains(flag.as_str()) == *present))
    }
}
