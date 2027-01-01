//! Local release evidence. Captions are parsed in memory and never sent to
//! a provider by loading or reviewing a cut.
pub mod authoring;
pub(super) mod media;
mod queue;
pub use queue::Episode;
mod release;
mod templates;
pub use templates::Template;
pub mod upload;
use anyhow::{Context, Result, ensure};
pub use release::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Srt,
    Vtt,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug)]
pub struct Transcript {
    revision: String,
    duration_ms: u64,
    cues: Vec<Cue>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Chapter {
    /// Zero-based position in the reviewed transcript revision.
    pub cue: usize,
    pub title: String,
}

fn timestamp(text: &str, format: Format) -> Result<u64> {
    let separator = if format == Format::Srt { ',' } else { '.' };
    let (clock, ms) = text.split_once(separator).context("Missing milliseconds")?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut fields = clock.rsplit(':');
    let sec = fields.next().context("Missing seconds")?;
    let min = fields.next().context("Missing minutes")?;
    let hours = match fields.next() {
        Some(h) => h,
        None if format == Format::Vtt => "00",
        _ => anyhow::bail!("Missing hours"),
    };
    ensure!(
        fields.next().is_none()
            && hours.len() >= 2
            && min.len() == 2
            && sec.len() == 2
            && ms.len() == 3
            && [hours, min, sec, ms].into_iter().all(digits),
        "Malformed timestamp {text}"
    );
    let (hours, min, sec, ms) = (
        hours.parse::<u64>()?,
        min.parse::<u64>()?,
        sec.parse::<u64>()?,
        ms.parse::<u64>()?,
    );
    ensure!(sec < 60 && min < 60, "Invalid minutes or seconds");
    hours
        .checked_mul(3_600_000)
        .and_then(|h| h.checked_add(min * 60_000 + sec * 1000 + ms))
        .context("Timestamp overflow")
}

fn cue(block: &str, format: Format, index: usize) -> Result<Cue> {
    let mut lines = block.lines();
    let first = lines.next().context("Empty cue")?;
    let timing = if first.contains("-->") {
        ensure!(format == Format::Vtt, "Missing SubRip sequence number");
        first
    } else {
        if format == Format::Srt {
            ensure!(
                first.bytes().all(|b| b.is_ascii_digit()) && first.parse::<usize>()? == index + 1,
                "Expected SubRip sequence {}",
                index + 1
            );
        } else {
            ensure!(
                !matches!(first, "STYLE" | "REGION" | "NOTE")
                    && !first.starts_with("NOTE ")
                    && !first.starts_with("NOTE\t"),
                "Unsupported WebVTT block"
            );
        }
        lines.next().context("Missing cue timing")?
    };
    let mut parts = timing.split_ascii_whitespace();
    let start_ms = timestamp(parts.next().context("Missing start")?, format)?;
    ensure!(
        parts.next() == Some("-->"),
        "Expected --> between timestamps"
    );
    let end_ms = timestamp(parts.next().context("Missing end")?, format)?;
    ensure!(parts.next().is_none(), "Cue settings are unsupported");
    ensure!(end_ms > start_ms, "Cue must have positive duration");
    let text = lines.collect::<Vec<_>>().join("\n");
    ensure!(
        !text.trim().is_empty() && text.len() <= 16384,
        "Missing or oversized cue text"
    );
    ensure!(
        !text.contains("-->") && !text.contains('<'),
        "Use plain text and separate cues with a blank line"
    );
    Ok(Cue {
        start_ms,
        end_ms,
        text,
    })
}

impl Transcript {
    pub fn parse(bytes: &[u8], format: Format, duration_ms: u64) -> Result<Self> {
        ensure!(
            bytes.len() <= 4 * 1024 * 1024 && duration_ms > 0,
            "Invalid transcript size or cut duration"
        );
        let raw = std::str::from_utf8(bytes).context("Expected UTF-8 captions")?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        ensure!(
            !normalized
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
            "Unexpected control character"
        );
        let mut blocks = normalized.split("\n\n");
        if format == Format::Vtt {
            let header = blocks.next().context("Missing WebVTT header")?;
            ensure!(
                (header == "WEBVTT"
                    || header.starts_with("WEBVTT ")
                    || header.starts_with("WEBVTT\t"))
                    && !header.contains("-->")
                    && !header.contains('\n'),
                "Expected WEBVTT header and a blank line"
            );
        }
        let mut cues: Vec<Cue> = vec![];
        for block in blocks {
            let block = block.trim_matches('\n');
            if block.is_empty() {
                continue;
            }
            let number = cues.len() + 1;
            ensure!(
                number <= 20_000 && block.len() <= 32768,
                "Too many cues or oversized block at cue {number}"
            );
            let item = cue(block, format, cues.len()).with_context(|| format!("Cue {number}"))?;
            ensure!(
                item.end_ms <= duration_ms,
                "Cue {number} extends beyond the finished video"
            );
            ensure!(
                cues.last()
                    .is_none_or(|prev| item.start_ms >= prev.start_ms),
                "Cue {number} starts out of order"
            );
            cues.push(item);
        }
        ensure!(!cues.is_empty(), "Transcript has no cues");
        let revision = format!(
            "{:x}",
            Sha256::new()
                .chain_update(b"qt.publisher.transcript.v1")
                .chain_update(match format {
                    Format::Srt => b"srt",
                    Format::Vtt => b"vtt",
                })
                .chain_update(duration_ms.to_be_bytes())
                .chain_update(bytes)
                .finalize()
        );
        Ok(Self {
            revision,
            duration_ms,
            cues,
        })
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Validate the actual whole-second chapter boundaries that will appear
    /// in the reviewed description, including the final segment of the cut.
    pub fn chapters(&self, chapters: &[Chapter]) -> Result<String> {
        ensure!(
            chapters.len() >= 3 && chapters.len() <= self.cues.len(),
            "Choose at least three chapter cues"
        );
        let mut previous = None;
        let mut lines = Vec::new();
        for chapter in chapters {
            let start = self
                .cues
                .get(chapter.cue)
                .context("Unknown chapter cue")?
                .start_ms
                / 1000;
            if let Some(last) = previous {
                ensure!(
                    start >= last + 10,
                    "Chapters must be in order and at least ten seconds apart"
                );
            } else {
                ensure!(start == 0, "First chapter must start at 00:00");
            }
            let title = chapter.title.trim();
            ensure!(
                !title.is_empty()
                    && title.len() <= 512
                    && !chapter.title.chars().any(char::is_control)
                    && !title.contains(['<', '>']),
                "Invalid chapter title"
            );
            let stamp = if start >= 3600 {
                format!("{}:{:02}:{:02}", start / 3600, start / 60 % 60, start % 60)
            } else {
                format!("{:02}:{:02}", start / 60, start % 60)
            };
            lines.push(format!("{stamp} {title}"));
            previous = Some(start);
        }
        ensure!(
            self.duration_ms / 1000 >= previous.unwrap_or_default() + 10,
            "Final chapter must last at least ten seconds"
        );
        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests;
