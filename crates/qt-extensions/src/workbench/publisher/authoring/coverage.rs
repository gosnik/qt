//! Literal promise-word and timing checks. These do not verify a visual claim.
use super::{Binding, Chapter, CueMatch, Manager, Prepared, Result, ensure};
use std::{collections::BTreeMap, ops::Range, path::Path};

#[derive(Clone, Debug)]
pub struct Coverage {
    pub promise: String,
    pub terms: Vec<PromiseTerm>,
    pub terms_truncated: bool,
    pub beats: Vec<CoverageBeat>,
    pub unassigned: Vec<usize>,
    pub chapters: Vec<ChapterIssue>,
}

#[derive(Clone, Debug)]
pub struct PromiseTerm {
    pub word: String,
    /// Zero-based script beat indices containing this word in title or line.
    pub beats: Vec<usize>,
    /// Zero-based transcript cue indices, capped at 256 per word.
    pub cues: Vec<usize>,
    pub cues_truncated: bool,
}

#[derive(Clone, Debug)]
pub struct CoverageBeat {
    pub id: String,
    pub title: String,
    pub first: usize,
    pub last: usize,
    pub planned_start_ms: u64,
    pub planned_end_ms: u64,
    pub actual: Option<Range<u64>>,
    /// Local text comparison suggestion, separate from the saved assignment.
    pub assignment: CueMatch,
    pub moved: bool,
    pub conflict: bool,
}

#[derive(Clone, Debug)]
pub struct ChapterIssue {
    pub beat: Option<usize>,
    pub chapter: Option<usize>,
    pub reason: String,
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
}

impl Binding {
    /// Inspect the saved plan without changing it or approving a release.
    /// Word absence is evidence of a wording difference, never a failed promise.
    pub fn coverage(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
        chapters: &[Chapter],
    ) -> Result<Coverage> {
        ensure!(chapters.len() <= 200, "Too many draft chapters");
        let book = self.live_plan(m, root, p, version)?;
        ensure!(
            book.script.sources(root)? == book.sources,
            "Script source changed. Review the script again."
        );
        let script = &book.script;
        let transcript = p.transcript();
        let mut terms = Vec::<PromiseTerm>::new();
        let mut by_word = BTreeMap::<String, usize>::new();
        let mut terms_truncated = false;
        for word in words(&script.brief) {
            if by_word.contains_key(&word) {
                continue;
            }
            if terms.len() == 64 || word.len() > 128 {
                terms_truncated = true;
                continue;
            }
            by_word.insert(word.clone(), terms.len());
            terms.push(PromiseTerm {
                word,
                beats: Vec::new(),
                cues: Vec::new(),
                cues_truncated: false,
            });
        }
        for (index, beat) in script.beats.iter().enumerate() {
            for word in words(&beat.title).chain(words(&beat.line)) {
                if let Some(&i) = by_word.get(&word)
                    && terms[i].beats.last() != Some(&index)
                {
                    terms[i].beats.push(index);
                }
            }
        }
        for (index, cue) in transcript.cues().iter().enumerate() {
            for word in words(&cue.text) {
                if let Some(&i) = by_word.get(&word) {
                    let term = &mut terms[i];
                    if term.cues.last() != Some(&index) {
                        if term.cues.len() < 256 {
                            term.cues.push(index);
                        } else {
                            term.cues_truncated = true;
                        }
                    }
                }
            }
        }

        let suggestions = super::alignment::compare(script, transcript);
        let mut beats = Vec::with_capacity(script.beats.len());
        let mut assigned = vec![false; transcript.cues().len()];
        let mut planned = 0_u64;
        for (beat, assignment) in script.beats.iter().zip(suggestions) {
            let actual = beat.range(transcript);
            if actual.is_some() {
                for used in &mut assigned[beat.cue..=beat.last()] {
                    *used = true;
                }
            }
            let end = planned + u64::from(beat.seconds) * 1000;
            beats.push(CoverageBeat {
                id: beat.id.clone(),
                title: beat.title.clone(),
                first: beat.cue,
                last: beat.last(),
                planned_start_ms: planned,
                planned_end_ms: end,
                actual,
                assignment,
                moved: false,
                conflict: false,
            });
            planned = end;
        }
        for i in 0..beats.len() {
            for j in i + 1..beats.len() {
                if let (Some(a), Some(b)) = (&beats[i].actual, &beats[j].actual) {
                    let moved = a.start > b.start;
                    let conflict = a.start < b.end && b.start < a.end;
                    if moved || conflict {
                        beats[i].moved |= moved;
                        beats[j].moved |= moved;
                        beats[i].conflict |= conflict;
                        beats[j].conflict |= conflict;
                    }
                }
            }
        }
        let unassigned = assigned
            .iter()
            .enumerate()
            .filter_map(|(i, used)| (!used).then_some(i))
            .collect();
        let mut issues = Vec::new();
        let mut matched = vec![false; chapters.len()];
        let mut linked = vec![None; script.beats.len()];
        // Reserve exact matches before matching changed titles or starts.
        for (i, beat) in script.beats.iter().enumerate() {
            if let Some((j, _)) = chapters
                .iter()
                .enumerate()
                .find(|(j, c)| !matched[*j] && c.cue == beat.cue && c.title == beat.title)
            {
                matched[j] = true;
                linked[i] = Some(j);
            }
        }
        for (i, beat) in script.beats.iter().enumerate() {
            if linked[i].is_some() {
                continue;
            }
            let same_title = chapters
                .iter()
                .enumerate()
                .find(|(j, c)| !matched[*j] && c.title == beat.title)
                .map(|(j, _)| j);
            let same_cue = chapters
                .iter()
                .enumerate()
                .find(|(j, c)| !matched[*j] && c.cue == beat.cue)
                .map(|(j, _)| j);
            let (chapter, reason) = if let Some(j) = same_title {
                (Some(j), "Chapter start differs from the saved beat")
            } else if let Some(j) = same_cue {
                (Some(j), "Chapter title differs from the saved beat")
            } else {
                (None, "No draft chapter for this beat")
            };
            if let Some(j) = chapter {
                matched[j] = true;
                linked[i] = Some(j);
            }
            issues.push(ChapterIssue {
                beat: Some(i),
                chapter,
                reason: reason.into(),
            });
        }
        for (j, chapter) in chapters.iter().enumerate() {
            if !matched[j] {
                let exact = script
                    .beats
                    .iter()
                    .any(|b| b.title == chapter.title && b.cue == chapter.cue);
                issues.push(ChapterIssue {
                    beat: None,
                    chapter: Some(j),
                    reason: if exact {
                        "Duplicate draft chapter"
                    } else {
                        "Draft chapter has no matching beat"
                    }
                    .into(),
                });
            }
            if j > 0 && chapters[j - 1].cue >= chapter.cue {
                issues.push(ChapterIssue {
                    beat: None,
                    chapter: Some(j),
                    reason: "Draft chapter starts are not in chronological order".into(),
                });
            }
        }
        // Do not return a result from a revoked grant or superseded plan.
        let current = self.authoring(m, root)?;
        ensure!(
            serde_json::to_vec(&current)? == serde_json::to_vec(&book)?,
            "Episode changed. Compare coverage again."
        );
        Ok(Coverage {
            promise: script.brief.clone(),
            terms,
            terms_truncated,
            beats,
            unassigned,
            chapters: issues,
        })
    }
}
