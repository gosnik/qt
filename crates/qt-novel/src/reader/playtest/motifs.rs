//! Exact, private motif evidence in the rendered visits of one playtest.
use std::ops::Range;

use anyhow::{Result, ensure};

use super::Playtest;

const MAX_HITS: usize = 512;
const CONTEXT_CHARS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotifHit {
    /// One-based visit on this playtest's witness path.
    pub visit: usize,
    /// Zero-based Unicode scalar range in the rendered visit.
    pub chars: Range<usize>,
    /// Zero-based UTF-8 byte range in the rendered visit.
    pub bytes: Range<usize>,
    /// The match and up to 32 surrounding characters on either side.
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotifMatches {
    pub hits: Vec<MotifHit>,
    /// At least one additional occurrence was omitted.
    pub truncated: bool,
}

impl Playtest {
    /// Find an author-supplied phrase verbatim in the rendered visits. Matches
    /// are case-sensitive and non-overlapping, and never cross visit boundaries.
    /// This reports occurrences, without interpreting their thematic meaning.
    pub fn motifs(&self, phrase: &str) -> Result<MotifMatches> {
        ensure!(
            phrase.len() <= 512
                && (1..=128).contains(&phrase.chars().count())
                && phrase.chars().any(|c| !c.is_whitespace()),
            "Enter a phrase of 1–128 characters containing non-whitespace."
        );
        let phrase_chars = phrase.chars().count();
        let mut hits = Vec::new();
        for (index, visit) in self.visits.iter().enumerate() {
            let text = visit.markdown.as_str();
            let mut previous_end = 0;
            let mut char_end = 0;
            for (start, matched) in text.match_indices(phrase) {
                if hits.len() == MAX_HITS {
                    return Ok(MotifMatches {
                        hits,
                        truncated: true,
                    });
                }
                // Count only the gap since the preceding match. Recounting the
                // entire prefix for each hit is quadratic on Unicode passages.
                let char_start = char_end + text[previous_end..start].chars().count();
                let end = start + matched.len();
                char_end = char_start + phrase_chars;
                previous_end = end;
                let context_start = text[..start]
                    .char_indices()
                    .rev()
                    .nth(CONTEXT_CHARS - 1)
                    .map_or(0, |(i, _)| i);
                let context_end = text[end..]
                    .char_indices()
                    .nth(CONTEXT_CHARS)
                    .map_or(text.len(), |(i, _)| end + i);
                hits.push(MotifHit {
                    visit: index + 1,
                    chars: char_start..char_end,
                    bytes: start..end,
                    excerpt: text[context_start..context_end].to_owned(),
                });
            }
        }
        Ok(MotifMatches {
            hits,
            truncated: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlayPolicy, PlayStop, PlayVisit};

    fn run(texts: &[&str]) -> Playtest {
        Playtest {
            policy: PlayPolicy::First,
            limit: texts.len(),
            stop: PlayStop::Ending,
            visits: texts
                .iter()
                .map(|text| PlayVisit {
                    scene: "scene".into(),
                    title: "Scene".into(),
                    markdown: (*text).into(),
                    day: 0,
                    repeated_from: None,
                    offered: vec![],
                    destinations: vec![],
                    blocked: 0,
                    items_gained: vec![],
                    items_lost: vec![],
                    contract: None,
                    chosen: None,
                    chosen_slot: None,
                })
                .collect(),
        }
    }

    #[test]
    fn exact_unicode_offsets_and_non_overlapping_visits() -> Result<()> {
        let found = run(&["é🕯aaa", "AAaa", "a", "a"]).motifs("aa")?;
        assert!(!found.truncated);
        assert_eq!(found.hits.len(), 2);
        assert_eq!(found.hits[0].visit, 1);
        assert_eq!(found.hits[0].chars, 2..4);
        assert_eq!(found.hits[0].bytes, 6..8);
        assert_eq!(found.hits[1].visit, 2);
        assert_eq!(found.hits[1].chars, 2..4);
        assert!(run(&["ab", "cd"]).motifs("bc")?.hits.is_empty());
        assert!(run(&["test"]).motifs("").is_err());
        assert!(run(&["test"]).motifs(" \n").is_err());
        assert!(run(&["test"]).motifs(&"é".repeat(129)).is_err());
        Ok(())
    }

    #[test]
    fn bounds_hits_and_context_in_long_unicode_text() -> Result<()> {
        let text = "é".repeat(10_000);
        let found = run(&[&text]).motifs("é")?;
        assert_eq!(found.hits.len(), MAX_HITS);
        assert!(found.truncated);
        assert_eq!(found.hits[511].chars, 511..512);
        assert_eq!(found.hits[511].bytes, 1022..1024);
        assert_eq!(found.hits[511].excerpt.chars().count(), 65);
        let exact = "é".repeat(MAX_HITS);
        assert!(!run(&[&exact]).motifs("é")?.truncated);
        Ok(())
    }
}
