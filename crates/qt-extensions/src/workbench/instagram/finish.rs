//! A finished Reel can be handed off with Instagram Author alone. Never
//! carry a shot list, account, carousel approval or network job into it.
use super::{Binding, Manager, digest, local_media};
use crate::workbench::{
    archive,
    publisher::{self, media},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Draft {
    pub video: String,
    pub subtitles: String,
    pub cover_ms: u64,
    pub caption: String,
    pub description: String,
}

#[derive(Debug)]
pub struct Review {
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub cover: Vec<u8>,
    pub subtitles: String,
    pub cue_count: usize,
    pub video_hash: String,
    draft: Draft,
    version: u64,
    revision: String,
}
impl Review {
    pub fn draft(&self) -> &Draft {
        &self.draft
    }
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

// Media tools only open the pinned input's private copy. The video is bounded
// and streamed so a large project file cannot fill memory.
fn copy_video(root: &Path, relative: &str, destination: &Path) -> Result<String> {
    const MAX: u64 = 512 * 1024 * 1024;
    let mut file = local_media::open_source(root, relative)?;
    ensure!(
        (1..=MAX).contains(&file.metadata()?.len()),
        "Choose an MP4 up to 512 MiB"
    );
    let mut output = File::create_new(destination)?;
    let mut sha = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut size = 0;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        ensure!(size <= MAX, "Reel exceeds 512 MiB");
        sha.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
    }
    output.sync_all()?;
    Ok(format!("{:x}", sha.finalize()))
}

fn captions(root: &Path, relative: &str) -> Result<String> {
    const LIMIT: u64 = 256 * 1024;
    let mut text = String::new();
    local_media::open_source(root, relative)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= LIMIT, "Choose an SRT up to 256 KiB");
    Ok(text)
}

impl Binding {
    fn reel_revision(&self, review: &Review) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "instagram.finished-reel.v1",
            &self.0.selection,
            self.campaign_key(),
            review.version,
            &review.draft,
            review.duration_ms,
            review.width,
            review.height,
            &review.video_hash,
            digest(review.subtitles.as_bytes()),
            digest(&review.cover),
            review.cue_count,
        ))?))
    }

    pub fn review_reel(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        draft: &Draft,
    ) -> Result<Review> {
        self.with_current_draft(m, root, version, || Ok(()))?;
        ensure!(
            draft.video.to_ascii_lowercase().ends_with(".mp4")
                && draft.subtitles.to_ascii_lowercase().ends_with(".srt"),
            "Choose a project MP4 and an SRT file"
        );
        for text in [&draft.caption, &draft.description] {
            ensure!(
                !text.trim().is_empty() && text.len() <= 16384 && !text.contains('\0'),
                "Provide a caption and cover description up to 16 KiB each"
            );
        }
        let temp = tempfile::tempdir()?;
        let cut = temp.path().join("reel.mp4");
        let video_hash = copy_video(root, &draft.video, &cut)?;
        let subtitles = captions(root, &draft.subtitles)?;
        let (duration_ms, width, height, cover) = media::reel_cover(&cut, draft.cover_ms)?;
        let transcript = publisher::Transcript::parse(
            subtitles.as_bytes(),
            publisher::Format::Srt,
            duration_ms,
        )?;
        let mut review = Review {
            draft: draft.clone(),
            version,
            video_hash,
            subtitles,
            duration_ms,
            width,
            height,
            cover,
            cue_count: transcript.cues().len(),
            revision: String::new(),
        };
        review.revision = self.reel_revision(&review)?;
        self.with_current_draft(m, root, version, || Ok(review))
    }

    fn stage_reel(&self, m: &Manager, root: &Path, review: &Review, path: &Path) -> Result<()> {
        self.with_current_draft(m, root, review.version, || Ok(()))?;
        ensure!(
            self.reel_revision(review)? == review.revision,
            "Reel review changed. Review again."
        );
        ensure!(
            copy_video(root, &review.draft.video, path)? == review.video_hash
                && captions(root, &review.draft.subtitles)? == review.subtitles,
            "Media changed. Review again."
        );
        self.with_current_draft(m, root, review.version, || Ok(()))
    }

    pub fn play_finished_reel(&self, m: &Manager, root: &Path, review: &Review) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let cut = temp.path().join("reel.mp4");
        self.stage_reel(m, root, review, &cut)?;
        media::play_reel(&cut)?;
        self.with_current_draft(m, root, review.version, || Ok(()))
    }

    pub fn export_finished_reel(
        &self,
        m: &Manager,
        root: &Path,
        review: &Review,
    ) -> Result<PathBuf> {
        let root = root.canonicalize()?;
        self.with_current_draft(m, &root, review.version, || Ok(()))?;
        let stage = tempfile::Builder::new()
            .prefix(".reel-")
            .tempdir_in(&root)?;
        self.stage_reel(m, &root, review, &stage.path().join("reel.mp4"))?;
        for (name, bytes) in [
            ("cover.jpg", review.cover.as_slice()),
            ("captions.srt", review.subtitles.as_bytes()),
            ("caption.txt", review.draft.caption.as_bytes()),
            ("description.txt", review.draft.description.as_bytes()),
        ] {
            let mut file = File::create_new(stage.path().join(name))?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        #[cfg(not(windows))]
        archive::sync_directory(stage.path())?;
        self.with_current_draft(m, &root, review.version, || {
            let out = root.join(format!("reel-{}", review.revision));
            archive::publish_no_replace(stage.path(), &out)
                .context("Cannot replace an existing Reel export")?;
            let _ = stage.keep();
            #[cfg(not(windows))]
            archive::sync_directory(&root)?;
            Ok(out)
        })
    }
}
