//! Narrative identity belongs to the notebook. A matching name alone never
//! changes an author's prose or turns an unlinked mention into evidence.
use super::{Bible, Book, Viewpoint, continuity, entities};
use crate::{Reader, ReadingRoute, writer_profile::digest};
use anyhow::{Result, ensure};
use markdown::{ParseOptions, mdast::Node};
use serde_json::Value;
use std::path::Path;
use std::{collections::BTreeMap, ops::Range, sync::Arc};

#[derive(Debug)]
pub struct Mention {
    pub bytes: Range<usize>,
    pub selection: [usize; 2],
    pub line: usize,
    pub label: String,
    pub identity: Identity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    Linked(String),
    Candidates(Arc<[String]>),
}

type Names = BTreeMap<String, BTreeMap<String, bool>>;

fn prose(node: &Node, spans: &mut Vec<Range<usize>>) {
    match node {
        Node::Text(t) => {
            if let Some(pos) = &t.position {
                spans.push(pos.start.offset..pos.end.offset);
            }
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                prose(child, spans);
            }
        }
    }
}

/// A source-linked, local wording observation; it never changes the draft.
#[derive(Debug, PartialEq, Eq)]
pub struct WordingHit {
    pub line: usize,
    pub selection: [usize; 2],
    pub excerpt: String,
}

pub fn wording_violations(draft: &str, phrase: &str) -> Result<Vec<WordingHit>> {
    ensure!(
        !phrase.trim().is_empty()
            && phrase.chars().count() <= 128
            && !phrase.contains(['\r', '\n']),
        "Enter a single-line phrase of at most 128 characters."
    );
    let mut options = ParseOptions::default();
    options.constructs.frontmatter = true;
    let tree = markdown::to_mdast(draft, &options).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut spans = Vec::new();
    prose(&tree, &mut spans);
    let url = regex::Regex::new(
        r"(?i)(?:[a-z][a-z0-9+.-]*://|www\.)[^\s<>]+|[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}",
    )?;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut hits = Vec::new();
    let (mut offset, mut scalar, mut line) = (0, 0, 1);
    for span in spans {
        let part = &draft[span.clone()];
        let urls: Vec<_> = url.find_iter(part).map(|m| m.range()).collect();
        for (at, _) in part
            .char_indices()
            .filter(|(at, _)| part[*at..].starts_with(phrase))
        {
            let end = at + phrase.len();
            let next_url = urls.partition_point(|r| r.end <= at);
            if urls.get(next_url).is_some_and(|r| r.start < end)
                || part[..at].chars().next_back().is_some_and(word)
                || part[end..].chars().next().is_some_and(word)
            {
                continue;
            }
            ensure!(
                hits.len() < 10_000,
                "Too many wording matches. Narrow the draft first."
            );
            let start = span.start + at;
            let gap = &draft[offset..start];
            line += gap.bytes().filter(|&b| b == b'\n').count();
            scalar += gap.chars().count();
            offset = start;
            let left = urls.get(next_url.wrapping_sub(1)).map_or(0, |r| r.end);
            let right = urls.get(next_url).map_or(part.len(), |r| r.start);
            let before: String = part[left..at]
                .chars()
                .rev()
                .take_while(|c| !matches!(c, '\r' | '\n'))
                .take(40)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            let after: String = part[end..right]
                .chars()
                .take_while(|c| !matches!(c, '\r' | '\n'))
                .take(40)
                .collect();
            hits.push(WordingHit {
                line,
                selection: [scalar, scalar + phrase.chars().count()],
                excerpt: format!("{before}{phrase}{after}"),
            });
        }
    }
    Ok(hits)
}

#[derive(Debug, PartialEq, Eq)]
pub struct AliasPreview {
    pub text: String,
    pub lines: Vec<usize>,
    pub first: [usize; 2],
}

impl Bible {
    pub fn alias_preview(
        &self,
        draft: &str,
        id: &str,
        from: &str,
        to: &str,
    ) -> Result<AliasPreview> {
        let safe = |s: &str| {
            !s.is_empty()
                && s.chars().count() <= 128
                && s.trim() == s
                && s.chars().next().is_some_and(char::is_alphanumeric)
                && s.chars().next_back().is_some_and(char::is_alphanumeric)
                && s.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-'))
        };
        ensure!(
            safe(from) && safe(to) && from != to,
            "Choose distinct plain aliases."
        );
        let entry = self
            .entries
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Unknown entity"))?;
        ensure!(
            entry.confirmed_aliases.iter().any(|a| a == from)
                && entry.confirmed_aliases.iter().any(|a| a == to),
            "Both aliases must be confirmed for this entity."
        );
        for alias in [from, to] {
            ensure!(
                self.entries.iter().all(|(other, e)| other == id
                    || (e.name != alias && !e.confirmed_aliases.iter().any(|a| a == alias))),
                "Alias is ambiguous."
            );
        }
        // Reference link labels carry Markdown identity, so leave them untouched.
        fn references(node: &Node, out: &mut Vec<Range<usize>>) {
            if matches!(
                node,
                Node::LinkReference(_)
                    | Node::ImageReference(_)
                    | Node::Definition(_)
                    | Node::FootnoteReference(_)
                    | Node::FootnoteDefinition(_)
            ) {
                if let Some(pos) = node.position() {
                    out.push(pos.start.offset..pos.end.offset);
                }
            } else {
                for child in node.children().into_iter().flatten() {
                    references(child, out);
                }
            }
        }
        let offsets: Vec<_> = draft
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(draft.len()))
            .collect();
        let mut options = ParseOptions::default();
        options.constructs.frontmatter = true;
        options.constructs.gfm_footnote_definition = true;
        options.constructs.gfm_label_start_footnote = true;
        let tree = markdown::to_mdast(draft, &options).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut protected = Vec::new();
        references(&tree, &mut protected);
        protected.sort_by_key(|r| r.start);
        let observations: Vec<_> = wording_violations(draft, from)?
            .into_iter()
            .filter(|hit| {
                let start = offsets[hit.selection[0]];
                let end = offsets[hit.selection[1]];
                !draft[..start].ends_with('@')
                    && !protected
                        .get(protected.partition_point(|r| r.end <= start))
                        .is_some_and(|r| r.start < end)
            })
            .collect();
        ensure!(
            !observations.is_empty() && observations.len() <= 200,
            "Select between one and 200 occurrences."
        );
        ensure!(
            observations
                .windows(2)
                .all(|pair| pair[0].selection[1] <= pair[1].selection[0]),
            "Overlapping occurrences need individual review."
        );
        let mentions = self.mentions(draft)?;
        for hit in &observations {
            ensure!(
                mentions
                    .binary_search_by_key(&hit.selection, |m| m.selection)
                    .ok()
                    .is_some_and(
                        |i| matches!(&mentions[i].identity, Identity::Linked(found) if found == id)
                    ),
                "Occurrence is ambiguous or overlaps another identity."
            );
        }
        let mut text = draft.to_owned();
        for hit in observations.iter().rev() {
            text.replace_range(offsets[hit.selection[0]]..offsets[hit.selection[1]], to);
        }
        fn structure(node: &Node, out: &mut Vec<(std::mem::Discriminant<Node>, usize)>) {
            let children = node.children();
            out.push((
                std::mem::discriminant(node),
                children.map_or(0, |c| c.len()),
            ));
            for child in children.into_iter().flatten() {
                structure(child, out);
            }
        }
        let revised = markdown::to_mdast(&text, &options).map_err(|e| anyhow::anyhow!("{e}"))?;
        let (mut original_shape, mut revised_shape) = (Vec::new(), Vec::new());
        structure(&tree, &mut original_shape);
        structure(&revised, &mut revised_shape);
        ensure!(
            original_shape == revised_shape,
            "Replacement would change Markdown structure."
        );
        let after = self.mentions(&text)?;
        let mut shift: isize = 0;
        for hit in &observations {
            let start = hit.selection[0]
                .checked_add_signed(shift)
                .ok_or_else(|| anyhow::anyhow!("Invalid offset"))?;
            let selection = [start, start + to.chars().count()];
            ensure!(
                after
                    .binary_search_by_key(&selection, |m| m.selection)
                    .ok()
                    .is_some_and(
                        |i| matches!(&after[i].identity, Identity::Linked(found) if found == id)
                    ),
                "Replacement would change identity or Markdown structure."
            );
            shift += to.chars().count() as isize - from.chars().count() as isize;
        }
        let start = observations[0].selection[0];
        Ok(AliasPreview {
            text,
            lines: observations.iter().map(|h| h.line).collect(),
            first: [start, start + to.chars().count()],
        })
    }

    /// The notebook may contain unrelated legacy alias fields. Only the
    /// author's explicit confirmed_aliases list authorizes automatic linking.
    pub fn mentions(&self, draft: &str) -> Result<Vec<Mention>> {
        let mut names = Names::new();
        for (id, entry) in &self.entries {
            names
                .entry(entry.name.trim().to_owned())
                .or_default()
                .insert(id.clone(), false);
            for alias in &entry.confirmed_aliases {
                let alias = alias.trim();
                ensure!(
                    super::bible::valid_alias(alias),
                    "Invalid confirmed alias for @{id}"
                );
                names
                    .entry(alias.into())
                    .or_default()
                    .insert(id.clone(), true);
            }
        }
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let identities = names
            .iter()
            .map(|(label, candidates)| {
                let identity = if let Some((id, true)) = candidates.first_key_value()
                    && candidates.len() == 1
                {
                    Identity::Linked(id.clone())
                } else {
                    Identity::Candidates(candidates.keys().cloned().collect())
                };
                (label.as_str(), identity)
            })
            .collect::<BTreeMap<_, _>>();
        let mut keys = names.keys().collect::<Vec<_>>();
        keys.sort_by_key(|key| std::cmp::Reverse(key.len()));
        let mut pattern = String::from(r"@[a-zA-Z0-9_-]+");
        for key in keys {
            pattern.push('|');
            pattern.push_str(&regex::escape(key));
        }
        let matcher = regex::Regex::new(&pattern)?;
        let mut options = ParseOptions::default();
        options.constructs.frontmatter = true;
        let tree = markdown::to_mdast(draft, &options).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut spans = Vec::new();
        prose(&tree, &mut spans);
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '@');
        let mut rows = Vec::new();
        let (mut offset, mut scalar, mut line) = (0, 0, 1);
        for span in spans {
            let part = &draft[span.clone()];
            for hit in matcher.find_iter(part) {
                let start = span.start + hit.start();
                let end = span.start + hit.end();
                if draft[..start].chars().next_back().is_some_and(word)
                    || draft[end..].chars().next().is_some_and(word)
                {
                    continue;
                }
                let label = hit.as_str();
                let identity = if let Some(id) = label.strip_prefix('@') {
                    if !self.entries.contains_key(id) {
                        continue;
                    }
                    Identity::Linked(id.into())
                } else {
                    identities[label].clone()
                };
                ensure!(
                    rows.len() < 20_000,
                    "Too many mentions. Narrow the draft first."
                );
                let gap = &draft[offset..start];
                line += gap.bytes().filter(|&b| b == b'\n').count();
                scalar += gap.chars().count();
                offset = start;
                rows.push(Mention {
                    bytes: start..end,
                    selection: [scalar, scalar + label.chars().count()],
                    line,
                    label: label.into(),
                    identity,
                });
            }
        }
        Ok(rows)
    }

    /// Only approved, subject-linked facts already disclosed before this
    /// linear scene. Branching manuscripts require a separately verified route.
    pub fn prior_disclosures(
        &self,
        book: &Book,
        scene: &str,
        who: &Viewpoint,
    ) -> Result<BTreeMap<String, Vec<String>>> {
        let mut data: Value = serde_json::from_str(self.original())?;
        entities::resolve(&mut data, None)?;
        let at = book
            .scenes
            .iter()
            .position(|s| s.id == scene)
            .ok_or_else(|| anyhow::anyhow!("Unknown scene"))?;
        let mut result = BTreeMap::<String, Vec<String>>::new();
        if at == 0 {
            return Ok(result);
        }
        let visited = book.scenes[..at]
            .iter()
            .map(|s| s.id.clone())
            .collect::<Vec<_>>();
        for ((index, _), (fact, _)) in continuity::indexed_facts(&data, book, &visited, who, None)?
        {
            if let Some(id) = data["notes"][index]["subject_id"].as_str() {
                result.entry(id.to_owned()).or_default().push(fact);
            }
        }
        Ok(result)
    }
}

/// The checkpoint and saved manuscript are pinned independently of the live
/// draft. A reused save name must never silently switch a writer's viewpoint.
pub struct RouteScope {
    name: String,
    revision: String,
    pub label: String,
    pub facts: BTreeMap<String, Vec<String>>,
}

fn fingerprint(reader: &Reader, route: &ReadingRoute) -> Result<String> {
    let (book, prose) = reader.manuscript();
    let revisions = prose
        .iter()
        .map(|(id, text)| (id, digest(text)))
        .collect::<Vec<_>>();
    Ok(digest(&serde_json::to_string(&(
        book,
        &reader.structure,
        route,
        revisions,
    ))?))
}

impl RouteScope {
    pub fn verify(&self, root: &Path) -> Result<()> {
        let (reader, route) = Reader::resume(root, &self.name)?;
        ensure!(
            self.revision == fingerprint(&reader, &route)?,
            "Route or manuscript changed. Choose the saved route again."
        );
        Ok(())
    }
}

impl Bible {
    pub fn route_disclosures(
        &self,
        root: &Path,
        book: &Book,
        scene: &str,
        name: &str,
        who: &Viewpoint,
    ) -> Result<RouteScope> {
        let (reader, route) = Reader::resume(root, name)?;
        ensure!(
            reader.manuscript().0 == book && route.is_branching() && route.current() == scene,
            "Select a saved route at this scene."
        );
        let mut data: Value = serde_json::from_str(self.original())?;
        entities::resolve(&mut data, None)?;
        let (known, _) = continuity::prefix_from_notebook(&data, &reader, &route, None, who)?;
        let mut facts = BTreeMap::<String, Vec<String>>::new();
        for ((index, _), (fact, _)) in known {
            if let Some(id) = data["notes"][index]["subject_id"].as_str() {
                facts.entry(id.to_owned()).or_default().push(fact);
            }
        }
        let pov = match who {
            Viewpoint::Reader => "Reader",
            Viewpoint::Character(id) => id.as_str(),
        };
        Ok(RouteScope {
            name: name.into(),
            revision: fingerprint(&reader, &route)?,
            label: format!("{name} · {pov} · before {scene}"),
            facts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn references_distinguish_ids_aliases_and_candidates_in_markdown() {
        let bible = Bible::parse(
            json!({"entities":[
                {"id":"a","kind":"character","name":"Mara","confirmed_aliases":["La Lune","Moon"]},
                {"id":"b","kind":"character","name":"Mara","confirmed_aliases":["Moon"]},
                {"id":"c","kind":"location","name":"Café"}
            ]})
            .to_string(),
        )
        .unwrap();
        let text = "---\ntitle: @a\n---\n🌊 **@a** La Lune, Mara Moon Café.\n\n`@b` [go](site/@a) me@a @aa Marauder\n\n~~~\n@b\n~~~\n\n@b";
        let rows = bible.mentions(text).unwrap();
        assert_eq!(
            rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["@a", "La Lune", "Mara", "Moon", "Café", "@b"]
        );
        for r in &rows {
            assert_eq!(&text[r.bytes.clone()], r.label);
            let [a, b] = r.selection;
            assert_eq!(
                text.chars().skip(a).take(b - a).collect::<String>(),
                r.label
            );
        }
        assert_eq!(rows[1].identity, Identity::Linked("a".into()));
        assert_eq!(
            rows[2].identity,
            Identity::Candidates(["a".into(), "b".into()].into())
        );
        assert_eq!(rows[2].identity, rows[3].identity);
        assert_eq!(rows[4].identity, Identity::Candidates(["c".into()].into()));
        assert_eq!(rows[5].line, 12);
    }
    #[test]
    fn wording_checks_only_whole_prose_with_source_offsets() {
        let text = "---\r\ntitle: quiet sea\r\n---\r\n🌊 quiet sea, quiet seas. [quiet sea](https://example.org/quiet-sea) `quiet sea`\r\nhttps://example.org/quiet sea\r\n~~~\r\nquiet sea\r\n~~~";
        let hits = wording_violations(text, "quiet sea").unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].line, 4);
        for hit in &hits {
            assert_eq!(
                text.chars()
                    .skip(hit.selection[0])
                    .take(hit.selection[1] - hit.selection[0])
                    .collect::<String>(),
                "quiet sea"
            );
            assert!(!hit.excerpt.contains("https://"));
        }
        let overlapping = wording_violations("🌊 very very very", "very very").unwrap();
        assert_eq!(
            overlapping.iter().map(|h| h.selection).collect::<Vec<_>>(),
            [[2, 11], [7, 16]]
        );
        assert!(wording_violations(text, "").is_err());
        assert!(wording_violations(text, &"a".repeat(129)).is_err());
    }
    #[test]
    fn alias_preview_is_scoped_and_source_preserving() {
        let bible = Bible::parse(
            json!({"entities":[{"id":"a","kind":"character","name":"Mara","confirmed_aliases":["La Lune","Moon"]}]})
                .to_string(),
        )
        .unwrap();
        let draft = "---\r\ntitle: La Lune\r\n---\r\n🌊 La Lune [La Lune](https://example.org/La%20Lune) `La Lune` @a\r\nhttps://example.org/La Lune";
        let preview = bible.alias_preview(draft, "a", "La Lune", "Moon").unwrap();
        assert_eq!(preview.lines, [4, 4]);
        assert_eq!(
            preview
                .text
                .chars()
                .skip(preview.first[0])
                .take(4)
                .collect::<String>(),
            "Moon"
        );
        assert!(preview.text.contains("title: La Lune"));
        assert!(
            preview
                .text
                .contains("[Moon](https://example.org/La%20Lune) `La Lune` @a")
        );
        assert!(
            bible
                .alias_preview(draft, "a", "La Lune", "[Moon]")
                .is_err()
        );
        assert!(
            bible
                .alias_preview(&"La Lune ".repeat(201), "a", "La Lune", "Moon")
                .is_err()
        );
        let protected = "La Lune @La Lune ftp://host/La Lune person@La.Lune [La Lune][ref]\n\n[ref]: https://example.org";
        let result = bible
            .alias_preview(protected, "a", "La Lune", "Moon")
            .unwrap();
        assert_eq!(
            result.text,
            "Moon @La Lune ftp://host/La Lune person@La.Lune [La Lune][ref]\n\n[ref]: https://example.org"
        );
        assert!(
            bible
                .alias_preview(draft, "a", "La Lune", &"a".repeat(129))
                .is_err()
        );
        let refs = Bible::parse(json!({"entities":[{"id":"a","kind":"character","name":"Person","confirmed_aliases":["Astra","Mara"]}]}).to_string()).unwrap();
        assert!(
            refs.alias_preview(
                "[Astra]\n\n[Mara]: https://example.org",
                "a",
                "Astra",
                "Mara"
            )
            .is_err()
        );
        assert!(
            refs.alias_preview("[^Astra]\n\n[^Mara]: note", "a", "Astra", "Mara")
                .is_err()
        );
        let ambiguous = Bible::parse(json!({"entities":[{"id":"a","kind":"character","name":"Mara","confirmed_aliases":["La Lune","Moon"]},{"id":"b","kind":"character","name":"Moon"}]}).to_string()).unwrap();
        assert!(
            ambiguous
                .alias_preview(draft, "a", "La Lune", "Moon")
                .is_err()
        );
    }
    #[test]
    fn hover_uses_prior_disclosed_linked_facts_only() {
        let book = Book {
            scenes: ["first", "now"]
                .map(|id| crate::Scene {
                    id: id.into(),
                    ..Default::default()
                })
                .to_vec(),
            ..Default::default()
        };
        let mut notes = vec![];
        for (claim, state, when) in [
            ("known", "approved", "first"),
            ("future", "approved", "now"),
            ("unconfirmed", "proposed", "first"),
        ] {
            notes.push(json!({"id":claim,"subject_id":"a","claim":claim,"state":state,"sources":[{"scene":"first"}],"reader_at":[when]}));
        }
        let bible = Bible::parse(
            json!({"notes":notes,"entities":[{"id":"a","kind":"character","name":"Mara"}]})
                .to_string(),
        )
        .unwrap();
        let facts = bible
            .prior_disclosures(&book, "now", &Viewpoint::Reader)
            .unwrap();
        assert_eq!(facts["a"].len(), 1);
        assert!(facts["a"][0].contains("known"));
        assert!(
            bible
                .prior_disclosures(&book, "now", &Viewpoint::Character("@a".into()))
                .unwrap()
                .is_empty()
        );
    }
}
