//! Transient, author-selected edits. No draft or diff is serializable.
//! Only a confirmed preference and its source fingerprints leave this session.
use super::*;
use std::collections::BTreeMap;

const LIMIT: usize = 32 * 1024;

#[derive(Debug)]
pub struct DraftPin {
    pub path: PathBuf,
    pub selection: Option<[usize; 2]>,
    before: String,
    prefix: (usize, String),
    suffix: (usize, String),
    original: String,
}

#[derive(Debug, Clone)]
pub struct Correction {
    pub evidence: Evidence,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Change {
    pub before: String,
    pub after: String,
}

#[derive(Default, Clone)]
pub struct Corrections {
    records: BTreeMap<PathBuf, Correction>,
}

pub struct Candidate {
    pub before: String,
    pub after: String,
    pub count: usize,
    sources: Vec<Evidence>,
}

impl DraftPin {
    pub fn capture(path: PathBuf, original: &str, selection: Option<[usize; 2]>) -> Result<Self> {
        ensure!(
            !path.as_os_str().is_empty()
                && path
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_))),
            "Choose a project file."
        );
        let (start, end) = if let Some([a, b]) = selection {
            ensure!(a < b, "Select a nonempty passage.");
            let mut positions = original
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(original.len()));
            (
                positions.nth(a).context("Draft selection changed.")?,
                positions
                    .nth(b - a - 1)
                    .context("Draft selection changed.")?,
            )
        } else {
            (0, original.len())
        };
        let text = &original[start..end];
        ensure!(
            !text.trim().is_empty() && text.len() <= LIMIT,
            "Pin up to 32 KiB of nonempty prose."
        );
        Ok(Self {
            path,
            selection,
            before: text.to_owned(),
            prefix: (start, digest(&original[..start])),
            suffix: (original.len() - end, digest(&original[end..])),
            original: digest(original),
        })
    }

    pub fn compare(&self, saved: &str) -> Result<Correction> {
        let start = self.prefix.0;
        let end = saved
            .len()
            .checked_sub(self.suffix.0)
            .context("Draft boundaries changed.")?;
        ensure!(
            start <= end
                && saved
                    .get(..start)
                    .is_some_and(|s| digest(s) == self.prefix.1)
                && saved.get(end..).is_some_and(|s| digest(s) == self.suffix.1),
            "Text outside the pinned passage changed. Pin a new draft."
        );
        let after = &saved[start..end];
        ensure!(after != self.before, "No change to the pinned draft.");
        ensure!(
            after.len() <= LIMIT && !after.trim().is_empty(),
            "Keep a nonempty edited passage up to 32 KiB."
        );
        let changes: Vec<_> = crate::suggestions(&self.before, after)
            .into_iter()
            .filter_map(|edit| {
                let before = self.before[edit.range].trim();
                let replacement = edit.replacement.trim();
                (before != replacement).then(|| Change {
                    before: before.to_owned(),
                    after: replacement.to_owned(),
                })
            })
            .collect();
        ensure!(!changes.is_empty(), "Only whitespace changed.");
        let start = self.selection.map_or(0, |span| span[0]);
        let selection = Some([start, start + after.chars().count()]);
        Ok(Correction {
            evidence: Evidence {
                path: self.path.clone(),
                selection,
                digest: digest(after),
                document_digest: digest(saved),
                analyzer: "Local draft comparison v1".into(),
                label: "Accepted edit".into(),
                summary: format!(
                    "{} changes · original revision {}",
                    changes.len(),
                    self.original
                ),
                ..Default::default()
            },
            changes,
        })
    }
}

impl Corrections {
    pub fn record(&mut self, correction: Correction) -> Result<()> {
        let path = &correction.evidence.path;
        ensure!(
            self.records.len() < 16 || self.records.contains_key(path),
            "Review up to 16 edited files at a time."
        );
        // Re-comparing overlapping selections cannot manufacture recurrence.
        self.records.insert(path.clone(), correction);
        Ok(())
    }

    pub fn candidates(&self) -> Vec<Candidate> {
        let mut groups = BTreeMap::<&Change, (usize, Vec<&Evidence>)>::new();
        for correction in self.records.values() {
            for change in &correction.changes {
                if change.before.len() + change.after.len() > 256 {
                    continue;
                }
                let (count, sources) = groups.entry(change).or_default();
                *count += 1;
                if sources
                    .last()
                    .is_none_or(|e| e.path != correction.evidence.path)
                {
                    sources.push(&correction.evidence);
                }
            }
        }
        let mut repeated: Vec<_> = groups
            .into_iter()
            .filter(|(_, (count, _))| *count >= 2)
            .collect();
        repeated.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
        repeated
            .into_iter()
            .take(64)
            .map(|(change, (count, sources))| Candidate {
                before: change.before.clone(),
                after: change.after.clone(),
                count,
                sources: sources.into_iter().cloned().collect(),
            })
            .collect()
    }
}

impl Candidate {
    pub fn sources(&self) -> &[Evidence] {
        &self.sources
    }

    pub fn evidence(&self, note: &str, avoid: bool) -> Result<Vec<Evidence>> {
        let note = note.trim();
        ensure!(
            !note.is_empty() && note.len() <= 512 && !note.contains(['\r', '\n']),
            "Enter one short preference."
        );
        let mut sources = self.sources.clone();
        for e in &mut sources {
            e.label = if avoid {
                "Correction · Avoid"
            } else {
                "Correction · Preserve"
            }
            .into();
            e.summary = format!(
                "{} matching edits across the reviewed sample. {}",
                self.count, e.summary
            );
            e.citations.push(Citation {
                provider: "Local".into(),
                model: "Draft comparison".into(),
                avoid,
                note_digest: digest(note),
                span: e.selection.context("Missing corrected passage")?,
                quote_digest: e.digest.clone(),
            });
        }
        Ok(sources)
    }
}
