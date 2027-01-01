//! Local suggestions only. A checked mapping returns an editable script.
use super::*;
use crate::workbench::publisher::Transcript;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchKind {
    Exact,
    Similar,
    Title,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueMatch {
    Found(usize, usize, MatchKind),
    Ambiguous,
    Missing,
}

pub struct Alignment {
    version: u64,
    script: String,
    video: String,
    transcript: String,
    episode: String,
    rows: Vec<CueMatch>,
}

impl Alignment {
    pub fn rows(&self) -> &[CueMatch] {
        &self.rows
    }
    pub fn matches(&self, p: &Prepared, version: u64) -> bool {
        self.version == version
            && self.video == p.video_hash()
            && self.transcript == p.transcript().revision()
            && self.episode == p.episode()
    }

    /// Resolve swaps together so neither intermediate assignment is persisted.
    fn draft(&self, script: &Script, selected: &BTreeSet<usize>) -> Result<Script> {
        ensure!(
            script.revision()? == self.script,
            "Script changed. Compare again."
        );
        ensure!(!selected.is_empty(), "Select proposed cue changes first.");
        let mut draft = script.clone();
        for &i in selected {
            let Some(CueMatch::Found(cue, last, _)) = self.rows.get(i) else {
                anyhow::bail!("Choose a unique suggestion for each selected beat.");
            };
            draft.beats[i].assign(*cue, *last);
        }
        Ok(draft)
    }
}

impl Binding {
    pub fn align_script(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
    ) -> Result<Alignment> {
        let book = self.live_plan(m, root, p, version)?;
        ensure!(
            book.script.sources(root)? == book.sources,
            "Script source changed. Review the script again."
        );
        let rows = compare(&book.script, p.transcript());
        drop(self.lease(m, root, true)?);
        Ok(Alignment {
            version,
            script: book.script.revision()?,
            video: p.video_hash().into(),
            transcript: p.transcript().revision().into(),
            episode: p.episode().into(),
            rows,
        })
    }

    pub fn apply_alignment(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        alignment: &Alignment,
        selected: &BTreeSet<usize>,
    ) -> Result<Script> {
        ensure!(
            alignment.matches(p, alignment.version),
            "Cut changed. Compare again."
        );
        let book = self.live_plan(m, root, p, alignment.version)?;
        ensure!(
            book.script.sources(root)? == book.sources,
            "Script source changed. Review the script again."
        );
        let draft = alignment.draft(&book.script, selected)?;
        draft.check_assignments(p.transcript())?;
        drop(self.lease(m, root, true)?);
        Ok(draft)
    }
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub(super) fn compare(script: &Script, transcript: &Transcript) -> Vec<CueMatch> {
    // Score each cue once against all beats. Keep no transcript-sized index.
    let beats: Vec<_> = script
        .beats
        .iter()
        .map(|beat| {
            let line = words(&beat.line);
            let unique = line.iter().cloned().collect::<BTreeSet<_>>();
            (words(&beat.title), line, unique)
        })
        .collect();
    let mut best = vec![(0, CueMatch::Missing); beats.len()];
    for (index, cue) in transcript.cues().iter().enumerate() {
        let (heading, body) = cue.text.split_once('\n').unwrap_or(("", &cue.text));
        let title = words(heading);
        let line = words(body);
        let full = words(&cue.text);
        let full_tokens: BTreeSet<_> = full.iter().collect();
        let body_tokens: BTreeSet<_> = line.iter().collect();
        // Only tokenize following cues when the current words are a prefix.
        // Reuse those tokens across all candidate beats at this start.
        let following: [std::cell::OnceCell<Vec<String>>; 7] = Default::default();
        for (i, (planned_title, planned, unique)) in beats.iter().enumerate() {
            let same_title = !title.is_empty() && title == *planned_title;
            let mut last = index;
            let prefix = if same_title && !planned.starts_with(&full) {
                &line
            } else {
                &full
            };
            let mut exact = !prefix.is_empty() && planned.starts_with(prefix);
            if exact {
                let mut remaining = &planned[prefix.len()..];
                for cache in &following {
                    if remaining.is_empty() {
                        break;
                    }
                    let Some(next) = transcript.cues().get(last + 1) else {
                        break;
                    };
                    if next.start_ms.saturating_sub(transcript.cues()[last].end_ms) > 2000 {
                        break;
                    }
                    let tokens = cache.get_or_init(|| words(&next.text));
                    if tokens.is_empty() || !remaining.starts_with(tokens) {
                        break;
                    }
                    remaining = &remaining[tokens.len()..];
                    last += 1;
                }
                exact = remaining.is_empty();
            }
            let (score, kind) = if exact {
                (300 + usize::from(same_title), MatchKind::Exact)
            } else {
                last = index;
                // Wrapped captions are ordinary prose unless the first line
                // corresponds to this particular beat's title.
                let tokens = if same_title {
                    &body_tokens
                } else {
                    &full_tokens
                };
                let overlap = tokens.iter().filter(|w| unique.contains(**w)).count();
                let dice = 200 * overlap / (tokens.len() + unique.len()).max(1);
                if overlap >= 2 && dice >= 60 {
                    (100 + dice + usize::from(same_title), MatchKind::Similar)
                } else if same_title {
                    (1, MatchKind::Title)
                } else {
                    continue;
                }
            };
            if score > best[i].0 {
                best[i] = (score, CueMatch::Found(index, last, kind));
            } else if score == best[i].0 {
                best[i].1 = CueMatch::Ambiguous;
            }
        }
    }
    best.into_iter().map(|(_, row)| row).collect()
}

#[test]
fn comparison_preserves_ties_and_missing_evidence() -> Result<()> {
    use crate::workbench::publisher::Format;
    let transcript = Transcript::parse(b"1\n00:00:00,000 --> 00:00:05,000\nKeep this line\n\n2\n00:00:05,000 --> 00:00:10,000\nKeep this line!\n\n3\n00:00:10,000 --> 00:00:15,000\nSlide\nLeave room for the title.\n", Format::Srt, 15000)?;
    let mut script = Script::default();
    for (title, text) in [
        ("Intro", "keep THIS line"),
        ("Closing", "Nothing comparable"),
        ("Slide", "Leave room for titles"),
        ("Slide", "Leave room for the title"),
        ("Slide", "Nothing comparable"),
    ] {
        script.beats.push(Beat {
            title: title.into(),
            line: text.into(),
            ..Beat::new(0)
        });
    }
    assert_eq!(
        compare(&script, &transcript),
        [
            CueMatch::Ambiguous,
            CueMatch::Missing,
            CueMatch::Found(2, 2, MatchKind::Similar),
            CueMatch::Found(2, 2, MatchKind::Exact),
            CueMatch::Found(2, 2, MatchKind::Title)
        ]
    );
    let wrapped = Transcript::parse(
        b"1\n00:00:00,250 --> 00:00:00,800\nLeave room for\nthe heading.\n",
        Format::Srt,
        1000,
    )?;
    assert_eq!(
        compare(&script, &wrapped)[3],
        CueMatch::Found(0, 0, MatchKind::Similar)
    );
    Ok(())
}

#[test]
fn distinct_cue_indices_can_overlap_in_time() -> Result<()> {
    use crate::workbench::publisher::Format;
    let transcript = Transcript::parse(b"1\n00:00:00,000 --> 00:00:12,000\nHello\n\n2\n00:00:04,000 --> 00:00:05,000\nworld\n\n3\n00:00:11,000 --> 00:00:15,000\nNext", Format::Srt, 15000)?;
    let mut first = Beat::new(0);
    first.assign(0, 1);
    assert_eq!(first.range(&transcript), Some(0..12000));
    let script = Script {
        beats: vec![first, Beat::new(2)],
        ..Default::default()
    };
    assert!(script.check_assignments(&transcript).is_err());
    Ok(())
}
