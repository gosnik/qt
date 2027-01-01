//! Compile an explicitly offered storylet to ordinary public choices.

use super::*;
use std::fmt::Write as _;

/// A choice offered from several scenes. Once-only offers share one public
/// discovery flag across all sources. Later edits to individual choices are
/// independent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storylet {
    pub sources: BTreeSet<String>,
    pub target: String,
    pub label: String,
    pub requires: Option<String>,
    pub once: bool,
}

impl Storylet {
    /// Stable identifier for reviewing the once-only flag before applying.
    /// Length prefixes make the input unambiguous even for punctuation in labels.
    pub fn once_id(&self) -> String {
        let mut key = String::from("qt-storylet-once-v1");
        for value in self.sources.iter().chain([&self.target, &self.label]) {
            let _ = write!(key, "|{}:{value}", value.len());
        }
        match &self.requires {
            Some(value) => {
                let _ = write!(key, "|some|{}:{value}", value.len());
            }
            None => key.push_str("|none"),
        }
        let hash = crate::writer_profile::digest(&key);
        format!("storylet-once-{}", &hash[..32])
    }
}

impl StoryStructure {
    /// Append one explicit choice per source, atomically. No return choices or
    /// additional metadata are created. The caller owns persistence and the
    /// snapshot/authority check for a reviewed offer.
    pub fn offer_storylet(&mut self, book: &Book, offer: &Storylet) -> Result<()> {
        ensure!(
            !offer.sources.is_empty() && offer.sources.len() <= 64,
            "Choose between 1 and 64 storylet sources."
        );
        ensure!(
            !offer.label.is_empty()
                && offer.label.trim() == offer.label
                && offer.label.chars().count() <= 200
                && !offer.label.chars().any(char::is_control),
            "Use a trimmed, single-line storylet label of at most 200 characters."
        );
        validate_identifier(&offer.target, "storylet target")?;
        let scenes: BTreeSet<&str> = book.scenes.iter().map(|s| s.id.as_str()).collect();
        ensure!(
            scenes.contains(offer.target.as_str()),
            "Missing storylet target."
        );
        for source in &offer.sources {
            validate_identifier(source, "storylet source")?;
            ensure!(
                scenes.contains(source.as_str()),
                "Missing storylet source `{source}`."
            );
            ensure!(
                source != &offer.target,
                "A storylet cannot offer itself from its target."
            );
            ensure!(
                !self.endings.contains(source),
                "Storylet source `{source}` is an ending."
            );
            ensure!(
                !self
                    .choices
                    .get(source)
                    .into_iter()
                    .flatten()
                    .any(|c| c.label == offer.label),
                "Source `{source}` already has a choice named `{}`.",
                offer.label
            );
        }
        if let Some(required) = &offer.requires {
            validate_identifier(required, "storylet prerequisite")?;
            ensure!(
                self.declared_discoveries().contains(required),
                "Unknown storylet prerequisite `{required}`."
            );
        }
        let once_id = offer.once.then(|| offer.once_id());
        if let Some(id) = &once_id {
            let collision = self.discoveries.values().any(|flags| flags.contains(id))
                || self.inventory_items.contains_key(id)
                || self.variants.values().any(|v| v.prose().flag == *id)
                || self.choices.values().flatten().any(|c| {
                    c.requires.contains(id)
                        || c.rules.forbids.contains(id)
                        || c.rules.grant.contains(id)
                        || c.rules.remove.contains(id)
                });
            ensure!(
                !collision && offer.requires.as_ref() != Some(id),
                "Storylet once-only flag already exists; review the offer."
            );
        }
        let mut next = self.clone();
        for source in &offer.sources {
            let mut choice = Choice {
                label: offer.label.clone(),
                to: offer.target.clone(),
                requires: offer.requires.iter().cloned().collect(),
                rules: ChoiceRules::default(),
                extra: BTreeMap::new(),
            };
            if let Some(id) = &once_id {
                choice.rules.grant.insert(id.clone());
                choice.rules.forbids.insert(id.clone());
            }
            next.choices.entry(source.clone()).or_default().push(choice);
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scene;

    fn book() -> Book {
        Book {
            scenes: ["a", "b", "c"]
                .into_iter()
                .map(|id| Scene {
                    id: id.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn offer() -> Storylet {
        Storylet {
            sources: ["a", "b"].into_iter().map(str::to_owned).collect(),
            target: "c".into(),
            label: "Explore".into(),
            requires: None,
            once: true,
        }
    }

    #[test]
    fn compiles_shared_once_flag_without_changing_existing_choices() -> Result<()> {
        let mut graph = StoryStructure::default();
        graph.add_choice("a", "Continue", "b")?;
        graph.discoveries.insert("a".into(), ["clue".into()].into());
        let offer = Storylet {
            requires: Some("clue".into()),
            ..offer()
        };
        let flag = offer.once_id();
        graph.offer_storylet(&book(), &offer)?;
        assert_eq!(graph.choices["a"][0].label, "Continue");
        assert_eq!(graph.choices["a"][1], graph.choices["b"][0]);
        let choice = &graph.choices["a"][1];
        assert!(choice.requires.contains("clue"));
        assert!(choice.rules.grant.contains(&flag));
        assert!(choice.rules.forbids.contains(&flag));
        assert!(!graph.choices.contains_key("c"));
        let mut state = RouteState::default();
        state.enter(&graph, "a");
        assert!(state.allows(choice));
        state.follow(&graph, choice);
        assert!(!state.allows(&graph.choices["b"][0]));
        Ok(())
    }

    #[test]
    fn rejects_invalid_offers_atomically_and_detects_guard_collisions() -> Result<()> {
        let base = StoryStructure::default();
        for invalid in [
            Storylet {
                sources: BTreeSet::new(),
                ..offer()
            },
            Storylet {
                sources: ["missing".into()].into(),
                ..offer()
            },
            Storylet {
                target: "a".into(),
                ..offer()
            },
            Storylet {
                requires: Some("missing".into()),
                ..offer()
            },
            Storylet {
                label: "bad\nlabel".into(),
                ..offer()
            },
        ] {
            let mut graph = base.clone();
            assert!(graph.offer_storylet(&book(), &invalid).is_err());
            assert_eq!(graph, base);
        }
        let mut ending = base.clone();
        ending.toggle_ending("b")?;
        let before = ending.clone();
        assert!(ending.offer_storylet(&book(), &offer()).is_err());
        assert_eq!(ending, before);
        let mut duplicate = base.clone();
        duplicate.add_choice("b", "Explore", "a")?;
        let before = duplicate.clone();
        assert!(duplicate.offer_storylet(&book(), &offer()).is_err());
        assert_eq!(duplicate, before);
        let mut collision = base;
        collision.add_choice("c", "Return", "a")?;
        collision.choices.get_mut("c").unwrap()[0]
            .rules
            .forbids
            .insert(offer().once_id());
        let before = collision.clone();
        assert!(collision.offer_storylet(&book(), &offer()).is_err());
        assert_eq!(collision, before);
        Ok(())
    }
}
