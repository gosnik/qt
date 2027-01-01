//! Author-reviewed source and timed-caption evidence. Never included in delivery exports.
use super::{Binding, Book, Context, Manager, Prepared, Result, digest, ensure, local_media};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::Read, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimRequest {
    pub beat_id: String,
    pub claim: String,
    pub quote: String,
    pub finding: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimEvidence {
    pub id: String,
    pub beat_id: String,
    pub claim: String,
    pub source: String,
    pub quote: String,
    pub source_hash: String,
    pub cue_text: String,
    pub finding: String,
    pub start_char: usize,
    pub end_char: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub script_revision: String,
    pub episode: String,
    pub video_revision: String,
    pub transcript_revision: String,
    pub first_cue: usize,
    pub last_cue: usize,
}

impl ClaimEvidence {
    fn request(&self) -> ClaimRequest {
        ClaimRequest {
            beat_id: self.beat_id.clone(),
            claim: self.claim.clone(),
            quote: self.quote.clone(),
            finding: self.finding.clone(),
        }
    }
}

fn bounded(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 4096 && !text.contains('\0')
}

pub(super) fn unique_span(text: &str, quote: &str) -> Result<(usize, usize)> {
    let start = text
        .find(quote)
        .context("Quote is not in the saved source")?;
    // Search from the next scalar, including overlapping occurrences.
    let next = start + quote.chars().next().context("Enter a quote")?.len_utf8();
    ensure!(
        !text[next..].contains(quote),
        "Quote occurs more than once in the saved source"
    );
    let first = text[..start].chars().count();
    Ok((first, first + quote.chars().count()))
}

fn bind(root: &Path, p: &Prepared, book: &Book, request: &ClaimRequest) -> Result<ClaimEvidence> {
    ensure!(
        bounded(&request.beat_id)
            && bounded(&request.claim)
            && bounded(&request.quote)
            && bounded(&request.finding),
        "Enter a bounded claim, source quote and author finding"
    );
    book.script.check_assignments(p.transcript())?;
    let mut beats = book.script.beats.iter().filter(|b| b.id == request.beat_id);
    let beat = beats.next().context("Select a saved beat")?;
    ensure!(beats.next().is_none(), "Ambiguous beat identity");
    let mut bytes = Vec::new();
    local_media::open_source(root, &beat.source)?
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 2 * 1024 * 1024, "Source is too large");
    let source_hash = digest(&bytes);
    ensure!(
        book.sources.get(&beat.source) == Some(&source_hash),
        "Script source changed. Review the script again."
    );
    let text = std::str::from_utf8(&bytes).context("Source must be UTF-8")?;
    let (start_char, end_char) = unique_span(text, &request.quote)?;
    let range = beat.range(p.transcript()).context("Missing cut cue")?;
    let cue_text = p
        .transcript()
        .cue_text(beat.cue, beat.last())
        .context("Missing cut text")?;
    ensure!(
        cue_text.len() <= 8192,
        "Cut text too large for claim evidence"
    );
    let script_revision = book.script.revision()?;
    // The identity excludes the finding so a repeated claim cannot be approved twice.
    let id = digest(&serde_json::to_vec(&(
        p.episode(),
        &script_revision,
        &request.beat_id,
        &request.claim,
        &request.quote,
    ))?);
    Ok(ClaimEvidence {
        id,
        beat_id: beat.id.clone(),
        claim: request.claim.clone(),
        source: beat.source.clone(),
        quote: request.quote.clone(),
        source_hash,
        cue_text,
        finding: request.finding.clone(),
        start_char,
        end_char,
        start_ms: range.start,
        end_ms: range.end,
        script_revision,
        episode: p.episode().into(),
        video_revision: p.video_hash().into(),
        transcript_revision: p.transcript().revision().into(),
        first_cue: beat.cue,
        last_cue: beat.last(),
    })
}

pub(super) fn validate(
    root: &Path,
    p: &Prepared,
    book: &Book,
    claims: &[ClaimEvidence],
) -> Result<()> {
    ensure!(claims.len() <= 100, "Too many claim findings");
    let mut seen = BTreeSet::new();
    for claim in claims {
        ensure!(seen.insert(&claim.id), "Duplicate claim evidence");
        ensure!(
            bind(root, p, book, &claim.request())? == *claim,
            "Claim evidence changed. Preview it again."
        );
    }
    Ok(())
}

impl Binding {
    /// Deliver evidence only while its saved episode, source and package grant
    /// still match. The synchronous consumer runs under the beat's live lease.
    pub fn with_current_claim<T>(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        book: &Book,
        claim: &ClaimEvidence,
        work: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let current = self.live_plan(m, root, p, book.version)?;
        ensure!(
            serde_json::to_vec(&current)? == serde_json::to_vec(book)?,
            "Episode changed. Reload the saved claim."
        );
        current.validate(root, p)?;
        validate(root, p, &current, std::slice::from_ref(claim))?;
        self.with_current_beat(m, root, &current, &claim.beat_id, &claim.quote, |_| work())
    }

    /// Preview only. Approval remains a separate explicit author action.
    pub fn preview_claim(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
        request: &ClaimRequest,
    ) -> Result<ClaimEvidence> {
        let book = self.live_plan(m, root, p, version)?;
        book.validate(root, p)?;
        let evidence = bind(root, p, &book, request)?;
        // Check the live package lease and episode revision after the source read.
        let current = self.authoring(m, root)?;
        ensure!(
            current.version == version
                && current.script == book.script
                && current.sources == book.sources,
            "Episode changed. Preview the claim again."
        );
        Ok(evidence)
    }
}

impl super::Beat {
    pub(super) fn validate_claims(&self, bytes: &[u8]) -> Result<()> {
        ensure!(self.claims.len() <= 16, "Mark at most 16 claims per beat.");
        let mut seen = BTreeSet::new();
        for item in &self.claims {
            ensure!(
                bounded(&item.claim) && seen.insert(&item.claim),
                "Enter distinct claims for {}.",
                self.title
            );
            if !item.quote.is_empty() {
                ensure!(
                    bounded(&item.quote),
                    "Enter a source quote of up to 4096 bytes."
                );
                let text = std::str::from_utf8(bytes).context("Source must be UTF-8")?;
                unique_span(text, &item.quote)
                    .with_context(|| format!("Check the source quote for {}", self.title))?;
            }
        }
        Ok(())
    }
}
