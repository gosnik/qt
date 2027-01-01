//! A planning record is separate from release approval and upload authority.
use super::{Binding, Chapter, Prepared, Transcript};
use crate::workbench::{Manager, digest, local_media, read, write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

mod alignment;
pub use alignment::{Alignment, CueMatch, MatchKind};
mod coverage;
pub use coverage::{ChapterIssue, Coverage, CoverageBeat, PromiseTerm};
mod import;
pub use import::ScriptImport;
mod footage;
pub use footage::Footage;
mod evidence;
pub use evidence::{ClaimEvidence, ClaimRequest};
mod blender;
mod guard;
mod history;
pub use history::ScriptSnapshot;
pub mod series;

#[cfg(test)]
mod tests;

fn id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Planned,
    Captured,
    Pickup,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shot {
    pub id: String,
    pub role: String,
    pub status: Status,
    /// Omit the default so opening a legacy plan preserves its revision.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footage: Option<Footage>,
}
impl Default for Shot {
    fn default() -> Self {
        Self {
            id: id(),
            role: "Title card".into(),
            required: false,
            status: Status::Planned,
            footage: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlannedClaim {
    pub claim: String,
    pub quote: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Beat {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<PlannedClaim>,
    pub id: String,
    pub title: String,
    pub line: String,
    pub source: String,
    pub seconds: u32,
    pub cue: usize,
    /// Inclusive final cue. Omitted on single cues to preserve signed-off revisions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_cue: Option<usize>,
    pub shots: Vec<Shot>,
}

impl Transcript {
    pub fn cue_range(&self, first: usize, last: usize) -> Option<std::ops::Range<u64>> {
        let cues = self.cues().get(first..=last)?;
        Some(cues.first()?.start_ms..cues.iter().map(|c| c.end_ms).max()?)
    }

    pub fn cue_text(&self, first: usize, last: usize) -> Option<String> {
        let cues = self.cues().get(first..=last)?;
        cues.first()?;
        Some(
            cues.iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

impl Beat {
    pub fn last(&self) -> usize {
        self.last_cue.unwrap_or(self.cue)
    }

    pub fn range(&self, transcript: &Transcript) -> Option<std::ops::Range<u64>> {
        transcript.cue_range(self.cue, self.last())
    }

    pub fn assign(&mut self, first: usize, last: usize) {
        self.cue = first;
        self.last_cue = (first != last).then_some(last);
    }

    pub fn new(cue: usize) -> Self {
        Self {
            id: id(),
            claims: Vec::new(),
            title: String::new(),
            line: String::new(),
            source: String::new(),
            seconds: 10,
            cue,
            last_cue: None,
            shots: vec![Shot::default()],
        }
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Script {
    pub brief: String,
    pub beats: Vec<Beat>,
}

impl Script {
    pub fn from_cut(p: &Prepared) -> Self {
        Self {
            brief: String::new(),
            beats: p
                .transcript()
                .cues()
                .iter()
                .take(100)
                .enumerate()
                .map(|(i, c)| {
                    let (title, line) = c.text.split_once('\n').unwrap_or((&c.text, &c.text));
                    Beat {
                        title: title.to_owned(),
                        line: line.to_owned(),
                        source: p.sources().transcript.clone(),
                        seconds: ((c.end_ms - c.start_ms) / 1000).clamp(1, 86400) as u32,
                        ..Beat::new(i)
                    }
                })
                .collect(),
        }
    }
    pub fn revision(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(self)?))
    }
    pub fn moved(&self) -> bool {
        self.beats.windows(2).any(|w| w[0].cue > w[1].cue)
    }
    fn check_assignments(&self, transcript: &Transcript) -> Result<()> {
        let mut beats: Vec<_> = self.beats.iter().enumerate().collect();
        beats.sort_by_key(|(_, b)| b.cue);
        let mut previous = None;
        for (i, beat) in beats {
            let range = beat
                .range(transcript)
                .context("Match each beat to an existing cue range")?;
            if let Some((j, end)) = previous {
                ensure!(
                    end <= range.start,
                    "Beats {} and {} overlap in the cut. Adjust the selection or match manually.",
                    j,
                    i + 1
                );
            }
            previous = Some((i + 1, range.end));
        }
        Ok(())
    }

    fn sources(&self, root: &Path) -> Result<BTreeMap<String, String>> {
        ensure!(
            !self.brief.trim().is_empty() && (1..=100).contains(&self.beats.len()),
            "Enter a brief and one to 100 beats"
        );
        let mut seen = BTreeSet::new();
        let mut files = BTreeMap::new();
        let mut total = 0;
        for b in &self.beats {
            ensure!(
                !b.id.is_empty()
                    && seen.insert(&b.id)
                    && !b.title.trim().is_empty()
                    && !b.line.trim().is_empty()
                    && b.seconds > 0,
                "Check beat title, line and estimate"
            );
            ensure!(
                !b.shots.is_empty()
                    && b.shots.iter().all(|s| !s.id.is_empty()
                        && seen.insert(&s.id)
                        && !s.role.trim().is_empty()),
                "Each beat needs a distinct shot with a role"
            );
            if !files.contains_key(&b.source) {
                let bytes = source_bytes(root, &b.source)?;
                let (hash, size) = (digest(&bytes), bytes.len());
                for beat in self.beats.iter().filter(|beat| beat.source == b.source) {
                    beat.validate_claims(&bytes)?;
                }
                total += size;
                ensure!(total <= 16 * 1024 * 1024, "Source references too large");
                files.insert(b.source.clone(), hash);
            }
        }
        footage::validate(self, root)?;
        Ok(files)
    }
}

fn source_bytes(root: &Path, source: &str) -> Result<Vec<u8>> {
    let file = local_media::open_source(root, source)?;
    let mut bytes = Vec::new();
    file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= 2 * 1024 * 1024,
        "Source references too large"
    );
    Ok(bytes)
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Decision {
    pub intentional_order: bool,
    pub visual: String,
    pub wording: String,
    pub timing: bool,
}
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub beat_id: String,
    pub at_ms: u64,
    pub author: String,
    pub text: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Revision {
    /// Zero-based references to immutable notes on the immediately preceding review.
    pub accepted: Vec<usize>,
    pub wording: String,
    pub visual: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Review {
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub revision: Option<Revision>,
    pub version: u64,
    pub script: String,
    pub video: String,
    pub transcript: String,
    pub episode: String,
    pub decision: Decision,
    pub chapters: Vec<Chapter>,
    pub quotes: Vec<String>,
    pub video_path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<ClaimEvidence>,
}
impl Review {
    pub fn matches(&self, p: &Prepared) -> bool {
        self.video == p.video_hash()
            && self.episode == p.episode()
            && self.transcript == p.transcript().revision()
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Book {
    pub version: u64,
    pub script: Script,
    pub history: Vec<Review>,
    sources: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_script: Option<String>,
}
impl Book {
    pub fn current(&self, p: &Prepared) -> Option<&Review> {
        self.history
            .last()
            .filter(|r| r.version == self.version && r.matches(p))
    }
    fn validate(&self, root: &Path, p: &Prepared) -> Result<Vec<Chapter>> {
        ensure!(
            self.script.sources(root)? == self.sources,
            "Script source changed. Review the script again."
        );
        let mut chapters = Vec::new();
        for b in &self.script.beats {
            ensure!(
                b.range(p.transcript()).is_some(),
                "Match each beat to an existing cue"
            );
            chapters.push(Chapter {
                cue: b.cue,
                title: b.title.clone(),
            });
        }
        chapters.sort_by_key(|c| c.cue);
        p.transcript().chapters(&chapters)?;
        Ok(chapters)
    }
}
impl Binding {
    pub fn authoring(&self, m: &Manager, root: &Path) -> Result<Book> {
        let _locks = self.lease(m, root, true)?;
        read(&self.file(m)?.with_extension("authoring.json"))
    }
    /// Resolve a saved beat source while holding its package lease through delivery.
    pub fn beat_source(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        beat_id: &str,
    ) -> Result<(String, String, impl Send + Sync + 'static)> {
        let locks = self.lease(m, root, true)?;
        let book: Book = read(&self.file(m)?.with_extension("authoring.json"))?;
        ensure!(book.version == version, "Reload the changed script");
        let mut matches = book.script.beats.iter().filter(|beat| beat.id == beat_id);
        let beat = matches
            .next()
            .context("Beat no longer exists. Reload the script.")?;
        ensure!(matches.next().is_none(), "Ambiguous beat identity");
        let expected = book
            .sources
            .get(&beat.source)
            .context("Saved source unavailable")?;
        let actual = digest(&source_bytes(root, &beat.source)?);
        ensure!(
            &actual == expected,
            "Script source changed. Review the script again."
        );
        Ok((beat.source.clone(), expected.clone(), locks))
    }

    fn commit_plan(&self, m: &Manager, root: &Path, mut book: Book, expected: u64) -> Result<Book> {
        let _locks = self.lease(m, root, false)?;
        let file = self.file(m)?.with_extension("authoring.json");
        let current = read::<Book>(&file)?;
        // Notes do not supersede approval. Compare the append-only annotation count
        // as well so a concurrent review or script save cannot drop a new note.
        let note_count = |b: &Book| b.history.iter().map(|r| r.notes.len()).sum::<usize>();
        let added = usize::from(book.version == expected);
        ensure!(
            current.version == expected && note_count(&current) + added == note_count(&book),
            "Episode changed. Reload before saving."
        );
        history::remember(&file, &current, &mut book)?;
        ensure!(
            serde_json::to_vec_pretty(&book)?.len() < 900_000,
            "Episode planning record too large"
        );
        write(&file, &book)?;
        Ok(book)
    }
    pub fn save_script(
        &self,
        m: &Manager,
        root: &Path,
        script: &Script,
        version: u64,
    ) -> Result<Book> {
        let mut book = self.authoring(m, root)?;
        ensure!(book.version == version, "Reload the changed script");
        book.sources = script.sources(root)?;
        book.script = script.clone();
        book.version = version.checked_add(1).context("Version exhausted")?;
        self.commit_plan(m, root, book, version)
    }
    fn live_plan(&self, m: &Manager, root: &Path, p: &Prepared, version: u64) -> Result<Book> {
        let live = self.prepare(m, root, p.sources())?;
        ensure!(
            p.video_hash() == live.video_hash()
                && p.transcript().revision() == live.transcript().revision()
                && live.episode() == p.episode(),
            "Cut changed. Prepare the files again."
        );
        let book = self.authoring(m, root)?;
        ensure!(book.version == version, "Reload the changed episode");
        Ok(book)
    }
    pub fn approve_cut(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        decision: &Decision,
        version: u64,
    ) -> Result<Book> {
        self.approve_cut_with_claims(m, root, p, decision, version, &[])
    }

    pub fn approve_cut_with_claims(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        decision: &Decision,
        version: u64,
        claims: &[ClaimEvidence],
    ) -> Result<Book> {
        let mut book = self.live_plan(m, root, p, version)?;
        book.script.check_assignments(p.transcript())?;
        let chapters = book.validate(root, p)?;
        evidence::validate(root, p, &book, claims)?;
        ensure!(
            !book.script.moved() || decision.intentional_order,
            "Review the changed order"
        );
        ensure!(
            !decision.visual.trim().is_empty() && !decision.wording.trim().is_empty(),
            "Record both visual and wording findings"
        );
        ensure!(decision.timing, "Approve the proposed timing separately");
        book.version = version.checked_add(1).context("Version exhausted")?;
        let quotes = book
            .script
            .beats
            .iter()
            .map(|b| {
                let range = b.range(p.transcript()).context("Missing beat range")?;
                let text = p
                    .transcript()
                    .cue_text(b.cue, b.last())
                    .context("Missing cut text")?;
                let text = if text.len() > 4096 {
                    format!(
                        "{}… [excerpt · cues {}–{}]",
                        &text[..text.floor_char_boundary(4096)],
                        b.cue + 1,
                        b.last() + 1
                    )
                } else {
                    text
                };
                Ok(format!(
                    "{} · planned {} · {}–{} ms · {}",
                    b.title, b.line, range.start, range.end, text
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        book.history.push(Review {
            notes: Vec::new(),
            revision: None,
            version: book.version,
            episode: p.episode().into(),
            script: book.script.revision()?,
            video: p.video_hash().into(),
            video_path: p.sources().video.clone(),
            transcript: p.transcript().revision().into(),
            decision: decision.clone(),
            chapters,
            quotes,
            claims: claims.to_vec(),
        });
        self.commit_plan(m, root, book, version)
    }
    fn reviewed_plan(&self, m: &Manager, root: &Path, p: &Prepared, version: u64) -> Result<Book> {
        let book = self.live_plan(m, root, p, version)?;
        let review = book
            .current(p)
            .context("Review the current cut and script first")?;
        let chapters = book.validate(root, p)?;
        evidence::validate(root, p, &book, &review.claims)?;
        ensure!(
            book.script.revision()? == review.script
                && review.decision.timing
                && chapters == review.chapters,
            "Review is stale"
        );
        Ok(book)
    }

    pub fn add_note(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
        note: &Note,
    ) -> Result<Book> {
        let mut book = self.reviewed_plan(m, root, p, version)?;
        let beat = book
            .script
            .beats
            .iter()
            .find(|b| b.id == note.beat_id)
            .context("Select a reviewed beat")?;
        let range = beat.range(p.transcript()).context("Missing cue")?;
        ensure!(
            range.contains(&note.at_ms),
            "Place feedback inside the selected cut range"
        );
        ensure!(
            !note.author.trim().is_empty() && !note.text.trim().is_empty(),
            "Enter a reviewer and a note"
        );
        let review = book.history.last_mut().context("Missing review")?;
        ensure!(!review.notes.contains(note), "This note is already saved");
        review.notes.push(note.clone());
        self.commit_plan(m, root, book, version)
    }

    pub fn revise_cut(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
        revision: &Revision,
    ) -> Result<Book> {
        let mut book = self.reviewed_plan(m, root, p, version)?;
        let mut next = book.current(p).context("Missing review")?.clone();
        let mut seen = BTreeSet::new();
        ensure!(
            !revision.accepted.is_empty()
                && revision
                    .accepted
                    .iter()
                    .all(|i| *i < next.notes.len() && seen.insert(*i)),
            "Select feedback from this review"
        );
        ensure!(
            !revision.wording.trim().is_empty()
                && !revision.visual.trim().is_empty()
                && (revision.wording.trim() != next.decision.wording.trim()
                    || revision.visual.trim() != next.decision.visual.trim()),
            "Update the wording or visual finding before accepting feedback"
        );
        book.version = version.checked_add(1).context("Version exhausted")?;
        next.version = book.version;
        next.notes.clear();
        next.revision = Some(revision.clone());
        next.decision.wording.clone_from(&revision.wording);
        next.decision.visual.clone_from(&revision.visual);
        book.history.push(next);
        self.commit_plan(m, root, book, version)
    }

    pub fn handoff(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
    ) -> Result<Vec<Chapter>> {
        let book = self.reviewed_plan(m, root, p, version)?;
        Ok(book
            .current(p)
            .context("Missing cut review")?
            .chapters
            .clone())
    }

    /// Local user action. Nothing from the release record or private review notes is exported.
    pub fn export_sheet(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
    ) -> Result<String> {
        use std::io::Write;
        let root = root.canonicalize()?;
        let book = self.authoring(m, &root)?;
        ensure!(
            book.version == version && book.current(p).is_some(),
            "Review the current cut and script first"
        );
        let bytes = book.production_sheet(p)?;
        let name = format!("production-v{version}-{}.json", &digest(&bytes)[..16]);
        let mut stage = tempfile::NamedTempFile::new_in(&root)?;
        stage.write_all(&bytes)?;
        stage.as_file().sync_all()?;

        // Probe media after staging, without holding a lock across ffprobe.
        let reviewed = self.reviewed_plan(m, &root, p, version)?;
        ensure!(
            reviewed.script == book.script && reviewed.sources == book.sources,
            "Episode changed during export"
        );
        let _locks = self.lease(m, &root, true)?;
        let current: Book = read(&self.file(m)?.with_extension("authoring.json"))?;
        ensure!(
            current.version == version,
            "Episode changed. Reload before exporting."
        );
        stage
            .persist_noclobber(root.join(&name))
            .map_err(|e| e.error)
            .map_err(|e| {
                let message = if e.kind() == std::io::ErrorKind::AlreadyExists {
                    format!("{name} already exists. Move it before exporting again.")
                } else {
                    format!("Could not save {name} · {e}")
                };
                anyhow::Error::new(e).context(message)
            })?;
        Ok(name)
    }
}

impl Book {
    fn production_sheet(&self, p: &Prepared) -> Result<Vec<u8>> {
        use serde_json::json;
        let mut shots = Vec::new();
        let mut pickups = Vec::new();
        let mut markers = Vec::new();
        let mut start = 0_u64;
        let mut repeated_bytes = 0;
        for beat in &self.script.beats {
            let end = start + u64::from(beat.seconds) * 1000;
            // Bound duplication of long beat fields across shot and pickup rows.
            repeated_bytes +=
                (beat.id.len() + beat.title.len() + beat.source.len()) * beat.shots.len();
            ensure!(
                repeated_bytes <= 4 * 1024 * 1024,
                "Production sheet too large. Shorten beat titles or split the plan."
            );
            for shot in &beat.shots {
                let mut row = json!({
                    "beat_id":beat.id, "title":beat.title, "source":beat.source,
                    "shot_id":shot.id, "role":shot.role, "status":shot.status,
                    "planned_start_ms":start, "planned_end_ms":end
                });
                if shot.required {
                    row["required"] = json!(true);
                }
                if let Some(footage) = &shot.footage {
                    row["footage"] = json!(footage);
                }
                if shot.status == Status::Pickup {
                    pickups.push(row.clone());
                }
                shots.push(row);
            }
            start = end;
            let range = beat.range(p.transcript()).context("Missing cut cue")?;
            let mut marker = json!({
                "beat_id":beat.id, "title":beat.title, "source":beat.source,
                "cue_index":beat.cue, "start_ms":range.start, "end_ms":range.end
            });
            if let Some(last) = beat.last_cue {
                marker["last_cue_index"] = json!(last);
            }
            markers.push((range.start, marker));
        }
        markers.sort_by_key(|(time, _)| *time);
        let markers: Vec<_> = markers.into_iter().map(|(_, marker)| marker).collect();
        Ok(serde_json::to_vec_pretty(&json!({
            "schema":"qt.production-sheet.v1", "episode":p.episode(),
            "review_version":self.version, "script_revision":self.script.revision()?,
            "video":p.sources().video, "video_revision":p.video_hash(),
            "transcript":p.sources().transcript, "transcript_revision":p.transcript().revision(),
            "source_revisions":self.sources, "shots":shots, "pickups":pickups, "markers":markers
        }))?)
    }
}
