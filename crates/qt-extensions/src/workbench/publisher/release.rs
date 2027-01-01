//! Release review is a local, revision-bound decision. It conveys no
//! authority to create a remote video, upload assets or contact a provider.
mod thumbnail;
pub use thumbnail::{ThumbnailCandidate, ThumbnailDraft};

use super::super::{
    Manager, Selection, SurfaceKind, Workbench, WorkbenchLock, digest, read, write,
};
use super::{Chapter, Format, Transcript, media};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Binding(
    pub(super) super::super::local_media::Access,
    pub(super) Option<String>,
);

impl Workbench {
    pub fn publisher_binding(&self) -> Option<&Binding> {
        self.publisher.as_ref()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub video: String,
    pub transcript: String,
    pub thumbnail: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CopyDraft {
    pub title: String,
    pub description: String,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub copy: CopyDraft,
    pub channel: String,
    pub language: String,
    pub caption_language: String,
    pub captions: bool,
    pub made_for_kids: Option<bool>,
    pub altered: Option<bool>,
    pub credits: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Evidence {
    episode: String,
    sources: Sources,
    media: media::Media,
    transcript_revision: String,
}

#[derive(Debug)]
pub struct Prepared {
    evidence: Evidence,
    transcript: Transcript,
    text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    version: u64,
    evidence: Option<Evidence>,
    pub metadata: Metadata,
    pub suggestion: Option<CopyDraft>,
    reviewed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template: Option<Box<super::Template>>,
}

impl Record {
    pub(super) fn attach_template(&mut self, template: super::Template) {
        self.template = Some(Box::new(template));
        self.reviewed = None;
    }
    pub fn template(&self) -> Option<&super::Template> {
        self.template
            .as_deref()
            .filter(|t| t.channel == self.metadata.channel)
    }
    pub fn detach_template(&mut self) {
        self.template = None;
    }

    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn sources(&self) -> Option<&Sources> {
        self.evidence.as_ref().map(|e| &e.sources)
    }
    pub fn reviewed_episode(&self) -> Option<&str> {
        self.evidence.as_ref().map(|e| e.episode.as_str())
    }
    pub fn reviewed(&self) -> Option<&str> {
        self.reviewed.as_deref()
    }
}

impl Prepared {
    pub fn sources(&self) -> &Sources {
        &self.evidence.sources
    }
    pub fn video_hash(&self) -> &str {
        &self.evidence.media.video_hash
    }
    pub fn thumbnail_hash(&self) -> Option<&str> {
        self.evidence.media.thumbnail_hash.as_deref()
    }
    pub fn duration_ms(&self) -> u64 {
        self.evidence.media.duration_ms
    }
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn episode(&self) -> &str {
        &self.evidence.episode
    }

    /// Explicitly invoked deterministic fixture. No model, credentials or
    /// transport. Each proposed chapter points to the original source cue.
    pub fn suggest(&self) -> CopyDraft {
        let mut chapters = Vec::new();
        let mut next = 0;
        for (cue, item) in self.transcript.cues().iter().enumerate() {
            let second = item.start_ms / 1000;
            if second >= next && second + 10 <= self.duration_ms() / 1000 && chapters.len() < 24 {
                chapters.push(Chapter {
                    cue,
                    title: item
                        .text
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect(),
                });
                next = second + 10;
            }
        }
        if self.transcript.chapters(&chapters).is_err() {
            chapters.clear();
        }
        let title = self.transcript.cues()[0]
            .text
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(100)
            .collect();
        let description = self
            .transcript
            .cues()
            .iter()
            .take(3)
            .map(|c| c.text.replace('\n', " "))
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(1200)
            .collect();
        CopyDraft {
            title,
            description,
            chapters,
        }
    }

    pub fn description(&self, data: &Metadata) -> Result<String> {
        let mut sections = Vec::new();
        if !data.copy.description.is_empty() {
            sections.push(data.copy.description.clone());
        }
        if !data.copy.chapters.is_empty() {
            sections.push(self.transcript.chapters(&data.copy.chapters)?);
        }
        if !data.credits.is_empty() {
            sections.push(format!("Credits\n{}", data.credits));
        }
        let text = sections.join("\n\n");
        ensure!(
            text.chars().count() <= 5000 && !text.contains(['<', '>', '\0']),
            "Invalid description or credits (5,000 characters maximum)"
        );
        Ok(text)
    }

    pub fn revision(&self, data: &Metadata) -> Result<String> {
        self.revision_for(&self.evidence, data)
    }

    fn revision_for(&self, evidence: &Evidence, data: &Metadata) -> Result<String> {
        validate_metadata(data)?;
        let description = self.description(data)?;
        Ok(digest(&serde_json::to_vec(&(
            "private-release-v1",
            evidence,
            data,
            description,
        ))?))
    }

    // A relocated job keeps its original release identity. Normal preparation,
    // authoring and approval still require exact path and episode equality.
    pub(super) fn relocated_revision(&self, record: &Record) -> Result<String> {
        let original = record.evidence.as_ref().context("No reviewed media")?;
        let current = &self.evidence;
        ensure!(
            original.media.video_hash == current.media.video_hash
                && original.media.duration_ms == current.media.duration_ms,
            "Video differs from the reviewed cut. Locate the original video."
        );
        ensure!(
            original.media.thumbnail_hash == current.media.thumbnail_hash,
            "Thumbnail differs from the review. Match the original thumbnail selection."
        );
        ensure!(
            original.transcript_revision == current.transcript_revision,
            "Transcript differs from the review. Locate the original caption file."
        );
        for (before, after) in [
            (&original.sources.video, &current.sources.video),
            (&original.sources.thumbnail, &current.sources.thumbnail),
        ] {
            let ext = |s: &str| Path::new(s).extension().map(|e| e.to_ascii_lowercase());
            ensure!(
                ext(before) == ext(after),
                "Use the same media file extensions as the approved release."
            );
        }
        self.revision_for(original, &record.metadata)
    }

    pub fn matches(&self, record: &Record) -> bool {
        record.evidence.as_ref() == Some(&self.evidence)
    }
}

impl Binding {
    pub(in crate::workbench) fn new(path: &Path, state: &Selection, id: &str, view: &str) -> Self {
        Self(
            super::super::local_media::Access::new(path, state, id, view),
            None,
        )
    }
    pub fn view(&self) -> &str {
        self.0.view()
    }
    pub(super) fn lease(
        &self,
        m: &Manager,
        root: &Path,
        shared: bool,
    ) -> Result<Vec<WorkbenchLock>> {
        self.0.lease(m, root, shared, SurfaceKind::Publisher)
    }
    /// Recheck an episode while the destination owns the project's write
    /// lease. Do not acquire the same project lock a second time.
    pub(in crate::workbench) fn pin_review(
        &self,
        m: &Manager,
        selection: &Path,
        version: u64,
        reviewed: &str,
    ) -> Result<Vec<WorkbenchLock>> {
        ensure!(
            selection == self.0.selection,
            "Choose an episode in this project"
        );
        let packages = self.0.pin_packages(m, SurfaceKind::Publisher)?;
        let current: Record = read(&self.file(m)?)?;
        ensure!(
            current.version() == version && current.reviewed() == Some(reviewed),
            "Episode changed. Preview it again."
        );
        Ok(packages)
    }

    pub(super) fn project_file(&self, m: &Manager) -> Result<PathBuf> {
        self.0.file(m, "publisher")
    }
    pub(super) fn file(&self, m: &Manager) -> Result<PathBuf> {
        let base = self.project_file(m)?;
        Ok(match &self.1 {
            None => base,
            Some(id) => base.with_extension("episodes").join(format!("{id}.json")),
        })
    }
    pub fn load(&self, m: &Manager, root: &Path) -> Result<Record> {
        let _locks = self.lease(m, root, true)?;
        read(&self.file(m)?)
    }

    pub(super) fn episode_id(&self, video: &str) -> Result<String> {
        let project = self
            .0
            .selection
            .file_stem()
            .context("Missing project ID")?
            .to_string_lossy();
        if let Some(id) = &self.1 {
            return Ok(digest(&serde_json::to_vec(&(
                "publisher-episode-v2",
                project,
                &self.0.owner.id,
                id,
                video,
            ))?));
        }
        Ok(digest(&serde_json::to_vec(&(
            project,
            &self.0.owner.id,
            video,
        ))?))
    }

    fn inspect(&self, root: &Path, sources: &Sources) -> Result<Prepared> {
        let file =
            media::path(root, &sources.transcript).context("Check the timed transcript path")?;
        let format = match file
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "vtt" => Format::Vtt,
            "srt" => Format::Srt,
            _ => anyhow::bail!("Choose an SRT or WebVTT transcript"),
        };
        let mut text = String::new();
        File::open(file)?
            .take(4 * 1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        let media = media::probe(
            root,
            &sources.video,
            (!sources.thumbnail.is_empty()).then_some(sources.thumbnail.as_str()),
        )?;
        let transcript = Transcript::parse(text.as_bytes(), format, media.duration_ms)?;
        let episode = self.episode_id(&sources.video)?;
        let evidence = Evidence {
            episode,
            sources: sources.clone(),
            media,
            transcript_revision: transcript.revision().into(),
        };
        Ok(Prepared {
            evidence,
            transcript,
            text,
        })
    }
    pub fn prepare(&self, m: &Manager, root: &Path, sources: &Sources) -> Result<Prepared> {
        drop(self.lease(m, root, true)?);
        let result = self.inspect(root, sources)?;
        drop(self.lease(m, root, true)?);
        Ok(result)
    }
    pub fn preview(
        &self,
        m: &Manager,
        root: &Path,
        prepared: &Prepared,
        cue: Option<usize>,
    ) -> Result<Vec<u8>> {
        drop(self.lease(m, root, true)?);
        let e = &prepared.evidence;
        let frame = if let Some(i) = cue {
            let at = prepared
                .transcript
                .cues()
                .get(i)
                .context("Unknown cue")?
                .start_ms;
            media::frame(root, &e.sources.video, &e.media.video_hash, Some(at))?
        } else {
            media::frame(
                root,
                &e.sources.thumbnail,
                e.media.thumbnail_hash.as_deref().context("No thumbnail")?,
                None,
            )?
        };
        drop(self.lease(m, root, true)?);
        Ok(frame)
    }

    /// A stale form may neither overwrite a newer review nor silently review a
    /// different cut. Re-probe outside the registry lock, then commit under CAS.
    pub fn save(
        &self,
        m: &Manager,
        root: &Path,
        prepared: &Prepared,
        mut draft: Record,
        review: Option<&str>,
    ) -> Result<Record> {
        drop(self.lease(m, root, true)?);
        let live = self.inspect(root, prepared.sources())?;
        ensure!(
            live.evidence == prepared.evidence,
            "Media or transcript changed. Prepare again and review."
        );
        if let Some(expected) = review {
            ensure!(
                live.revision(&draft.metadata)? == expected,
                "Review changed. Check the new release."
            );
        }
        let _locks = self.lease(m, root, false)?;
        self.ensure_editable(m)?;
        let path = self.file(m)?;
        let current: Record = read(&path)?;
        ensure!(
            draft.version == current.version,
            "Release changed in another window. Reload before saving."
        );
        draft.version = current
            .version
            .checked_add(1)
            .context("Release version exhausted")?;
        draft.evidence = Some(live.evidence);
        if draft.template().is_none() {
            draft.detach_template();
        }
        draft.reviewed = review.map(str::to_owned);
        write(&path, &draft)?;
        Ok(draft)
    }
}

pub(super) fn language(s: &str) -> bool {
    s.len() <= 35
        && s.split('-').enumerate().all(|(i, p)| {
            if i == 0 {
                (2..=3).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_alphabetic())
            } else {
                (1..=8).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_alphanumeric())
            }
        })
}

pub(super) fn validate_metadata(data: &Metadata) -> Result<()> {
    ensure!(
        data.made_for_kids.is_some() && data.altered.is_some(),
        "Specify audience and altered content"
    );
    ensure!(
        language(&data.language) && (!data.captions || language(&data.caption_language)),
        "Enter language codes such as en or en-GB"
    );
    validate_destination(data)
}
pub(super) fn validate_channel(channel: &str) -> Result<()> {
    ensure!(
        !channel.trim().is_empty()
            && channel.trim() == channel
            && channel.len() <= 128
            && channel
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
        "Enter the target channel ID"
    );
    Ok(())
}
pub(super) fn validate_destination(data: &Metadata) -> Result<()> {
    validate_channel(&data.channel)?;
    let title = &data.copy.title;
    ensure!(
        !title.trim().is_empty()
            && title.chars().count() <= 100
            && !title.contains(['<', '>'])
            && !title.chars().any(char::is_control),
        "Enter a title of up to 100 characters without angle brackets"
    );
    Ok(())
}
