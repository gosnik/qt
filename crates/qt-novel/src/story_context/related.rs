//! An ephemeral, reader-scoped embedding index. Only this preview's approved
//! corpus may supply results. No global memory store or cross-project cache.
use super::{Section, Source, digest, read};
use crate::Scene;
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

const PAGE_LINES: usize = 128;
pub(super) const MAX_PAGES: usize = 32;
const MAX_SCANNED_SCENES: usize = 4096;
const MAX_SCANNED_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Corpus {
    root: PathBuf,
    route_revision: Option<String>,
    covered: BTreeSet<usize>,
    query: String,
    passages: Vec<Section>,
    page: usize,
    has_next_page: bool,
    limit_reached: bool,
    // Local-only replay evidence, including earlier pages and duplicate-only
    // scenes. These revisions never become provider-facing sections.
    scanned: Vec<Source>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ranking {
    corpus: Arc<Corpus>,
    generation: String,
    order: Vec<usize>,
    selected: Option<BTreeSet<String>>,
}

fn unit(values: Vec<f32>) -> Result<Vec<f64>> {
    let norm = values
        .iter()
        .map(|v| f64::from(*v).powi(2))
        .sum::<f64>()
        .sqrt();
    ensure!(
        norm.is_finite() && norm > 0. && values.len() <= 65536,
        "Invalid local embedding"
    );
    Ok(values.into_iter().map(|v| f64::from(v) / norm).collect())
}

/// One literal hit per saved scene. The semantic path uses the same
/// source read so an unsuccessful literal query cannot bypass its scan cap.
pub(super) fn exact(text: &str, path: &Path, query: &str) -> Option<Section> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.chars().count();
        if line.to_lowercase().contains(query) {
            return Some(Section {
                evidence: Some(super::Evidence::Passage),
                decisions: Vec::new(),
                kind: "Earlier passage".into(),
                text: line.to_owned(),
                sources: vec![Source {
                    path: path.to_owned(),
                    revision: digest(text),
                    span: Some([start, end]),
                }],
            });
        }
        start = end;
    }
    None
}

impl Corpus {
    pub fn passages(&self) -> &[Section] {
        &self.passages
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn page(&self) -> usize {
        self.page
    }
    pub fn has_next_page(&self) -> bool {
        self.has_next_page
    }
    /// The bounded scan or page ceiling was reached before the end was known.
    pub fn limit_reached(&self) -> bool {
        self.limit_reached
    }
    pub(super) fn scanned_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.scanned.iter().map(|source| &source.path)
    }

    // Exact search returns a bounded excerpt per visit or scene. Other
    // lines containing the same query must still be eligible for selection.
    pub(super) fn mark_covered(&mut self, optional: &[Section]) {
        let lines: BTreeSet<_> = optional
            .iter()
            .filter(|s| {
                matches!(
                    s.evidence,
                    Some(super::Evidence::Visit { .. } | super::Evidence::Passage)
                )
            })
            .flat_map(|section| section.text.lines())
            .collect();
        for (index, passage) in self.passages.iter().enumerate() {
            if lines.contains(passage.text.trim_end_matches(['\r', '\n'])) {
                self.covered.insert(index);
            }
        }
    }

    pub(super) fn collect(
        root: &Path,
        earlier: &[Scene],
        query: &str,
        page: usize,
    ) -> Result<(Self, Vec<Section>)> {
        ensure!(
            page < MAX_PAGES,
            "Search page is outside the supported range."
        );
        let mut corpus = Self {
            root: root.to_owned(),
            route_revision: None,
            covered: BTreeSet::new(),
            query: query.to_owned(),
            passages: Vec::new(),
            page,
            has_next_page: false,
            limit_reached: false,
            scanned: Vec::new(),
            truncated: false,
        };
        // Retain only distinct bounded lines, including the preceding pages.
        // One lookahead line establishes whether another page exists.
        let mut seen = BTreeSet::new();
        let mut scanned_bytes = 0usize;
        let mut matches = Vec::new();
        let needle = query.to_lowercase();
        for scene in earlier.iter().rev() {
            if corpus.scanned.len() == MAX_SCANNED_SCENES {
                corpus.limit_reached = true;
                break;
            }
            let path = scene.path();
            let text = read(root, &path)?.context("Earlier scene missing")?;
            let source = Source {
                path,
                revision: digest(&text),
                span: None,
            };
            corpus.scanned.push(source.clone());
            scanned_bytes = scanned_bytes.saturating_add(text.len());
            if scanned_bytes > MAX_SCANNED_BYTES {
                corpus.limit_reached = true;
                break;
            }
            if matches.len() < 8
                && let Some(hit) = exact(&text, &source.path, &needle)
            {
                matches.push(hit);
            }
            if corpus.has_next_page || corpus.limit_reached {
                if matches.len() == 8 {
                    break;
                }
                continue;
            }
            let mut end = 0;
            for line in text.split_inclusive('\n') {
                let start = end;
                end += line.chars().count();
                if line.trim().is_empty() {
                    continue;
                }
                if line.len() > 1024 {
                    corpus.truncated = true;
                    continue;
                }
                if !seen.insert(line.to_owned()) {
                    continue;
                }
                if seen.len() <= page * PAGE_LINES {
                    continue;
                }
                if corpus.passages.len() == PAGE_LINES {
                    if page + 1 < MAX_PAGES {
                        corpus.has_next_page = true;
                    } else {
                        corpus.limit_reached = true;
                    }
                    break;
                }
                corpus.passages.push(Section {
                    evidence: Some(super::Evidence::Passage),
                    decisions: Vec::new(),
                    kind: "Related passage".into(),
                    text: line.to_owned(),
                    sources: vec![Source {
                        span: Some([start, end]),
                        ..source.clone()
                    }],
                });
            }
        }
        ensure!(
            !corpus.passages.is_empty(),
            "No eligible earlier passages on this page. Use exact search or an earlier page."
        );
        corpus.truncated |= corpus.has_next_page || corpus.limit_reached || page > 0;
        Ok((corpus, matches))
    }

    /// Run outside the manuscript lock, after the host confirms this source set.
    pub fn rank(
        self: &Arc<Self>,
        generation: String,
        mut embed: impl FnMut(&str, bool) -> Result<Vec<f32>>,
    ) -> Result<Ranking> {
        let query = unit(embed(&self.query, true)?)?;
        let mut scores = Vec::new();
        for (idx, passage) in self.passages.iter().enumerate() {
            let vector = unit(embed(&passage.text, false)?)?;
            ensure!(query.len() == vector.len(), "Embedding dimensions changed");
            let score: f64 = query.iter().zip(vector).map(|(a, b)| a * b).sum();
            if score > 0. {
                scores.push((idx, score));
            }
        }
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        Ok(Ranking {
            corpus: self.clone(),
            generation,
            selected: None,
            order: scores.into_iter().map(|(idx, _)| idx).collect(),
        })
    }
}

impl Ranking {
    pub fn generation(&self) -> &str {
        &self.generation
    }
    pub fn has_next_page(&self) -> bool {
        self.corpus.has_next_page()
    }
    pub fn candidates(&self) -> impl Iterator<Item = &Section> {
        self.order
            .iter()
            .filter(|i| !self.corpus.covered.contains(i))
            .map(|i| &self.corpus.passages[*i])
            .take(8)
    }

    pub fn awaiting_selection(&self) -> bool {
        self.selected.is_none()
    }

    pub fn select(&self, keys: BTreeSet<String>) -> Self {
        Self {
            selected: Some(keys),
            ..self.clone()
        }
    }

    pub(super) fn results(
        &self,
        current: &Corpus,
        excluded: &BTreeSet<String>,
    ) -> Result<Vec<Section>> {
        ensure!(
            &*self.corpus == current,
            "Semantic sources changed. Review them again."
        );
        Ok(self
            .candidates()
            .filter(|s| {
                self.selected
                    .as_ref()
                    .is_some_and(|keys| keys.contains(&s.key()))
                    && !excluded.contains(&s.key())
            })
            .cloned()
            .collect())
    }
}

/// Receives only prose already disclosed by the caller's reader projection.
#[derive(Default)]
pub(super) struct Lines {
    passages: Vec<Section>,
    seen: BTreeSet<String>,
    truncated: bool,
    pub(super) full: bool,
}

impl Lines {
    pub(super) fn add(&mut self, text: &str, source: Option<&Source>, kind: &str) {
        let mut end = 0;
        for line in text.split_inclusive('\n') {
            let start = end;
            end += line.chars().count();
            if line.trim().is_empty() {
                continue;
            }
            if line.len() > 1024 {
                self.truncated = true;
                continue;
            }
            if !self.seen.insert(line.to_owned()) {
                continue;
            }
            if self.passages.len() == 128 {
                self.truncated = true;
                self.full = true;
                break;
            }
            self.passages.push(Section {
                evidence: Some(super::Evidence::Passage),
                decisions: Vec::new(),
                kind: kind.into(),
                text: line.to_owned(),
                sources: source
                    .into_iter()
                    .map(|s| Source {
                        span: Some([start, end]),
                        ..s.clone()
                    })
                    .collect(),
            });
        }
    }

    pub(super) fn finish(
        self,
        root: &Path,
        query: &str,
        route_revision: Option<String>,
    ) -> Result<Corpus> {
        ensure!(
            !self.passages.is_empty(),
            "No eligible earlier passages for semantic search. Use exact search."
        );
        Ok(Corpus {
            root: root.to_owned(),
            query: query.to_owned(),
            route_revision,
            covered: BTreeSet::new(),
            passages: self.passages,
            page: 0,
            has_next_page: false,
            limit_reached: self.full,
            scanned: Vec::new(),
            truncated: self.truncated,
        })
    }
}
