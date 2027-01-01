//! Private thumbnail drafts, separate from release approval.
use super::*;
use std::io::Write;

#[derive(Clone, Debug)]
pub struct ThumbnailCandidate {
    episode: String,
    evidence: Evidence,
    cue: usize,
    time_ms: u64,
    rgb: Vec<u8>,
    size: [usize; 2],
    png: Vec<u8>,
}
impl ThumbnailCandidate {
    pub fn rgb(&self) -> &[u8] {
        &self.rgb
    }
    pub fn size(&self) -> [usize; 2] {
        self.size
    }
    pub fn cue(&self) -> usize {
        self.cue
    }
    pub fn time_ms(&self) -> u64 {
        self.time_ms
    }
    pub fn video_hash(&self) -> &str {
        &self.evidence.media.video_hash
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThumbnailDraft {
    pub version: u64,
    pub path: String,
    pub cue: usize,
    pub time_ms: u64,
    pub video_hash: String,
    #[serde(skip)]
    pub current: bool,
    episode: String,
    transcript: String,
    output_hash: String,
}

impl Binding {
    fn thumbnail_file(&self, m: &Manager) -> Result<PathBuf> {
        Ok(self.file(m)?.with_extension("thumbnail.json"))
    }
    fn thumbnail_record(&self, m: &Manager) -> Result<Option<ThumbnailDraft>> {
        let path = self.thumbnail_file(m)?;
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(read(&path)?))
    }
    pub fn thumbnail_preview(
        &self,
        m: &Manager,
        root: &Path,
        prepared: &Prepared,
        cue: usize,
    ) -> Result<ThumbnailCandidate> {
        drop(self.lease(m, root, true)?);
        let live = self.inspect(root, prepared.sources())?;
        ensure!(
            live.evidence == prepared.evidence,
            "Media or transcript changed. Prepare again."
        );
        let time_ms = live
            .transcript
            .cues()
            .get(cue)
            .context("Unknown cue")?
            .start_ms;
        let png = media::thumbnail_png(
            root,
            &live.evidence.sources.video,
            live.video_hash(),
            time_ms,
        )?;
        let preview = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?
            .thumbnail(480, 270)
            .to_rgb8();
        let size = [preview.width() as usize, preview.height() as usize];
        let rgb = preview.into_raw();
        ensure!(
            self.inspect(root, prepared.sources())?.evidence == live.evidence,
            "Media or transcript changed. Prepare again."
        );
        drop(self.lease(m, root, true)?);
        Ok(ThumbnailCandidate {
            episode: live.episode().into(),
            evidence: live.evidence,
            cue,
            time_ms,
            rgb,
            size,
            png,
        })
    }
    pub fn thumbnail_draft(
        &self,
        m: &Manager,
        root: &Path,
        prepared: &Prepared,
    ) -> Result<Option<ThumbnailDraft>> {
        let lease = self.lease(m, root, true)?;
        ensure!(
            self.episode_id(&prepared.sources().video)? == prepared.episode(),
            "Prepared cut belongs to another episode"
        );
        let Some(mut draft) = self.thumbnail_record(m)? else {
            return Ok(None);
        };
        let saved = draft.clone();
        drop(lease);
        let live = self.inspect(root, prepared.sources()).ok();
        draft.current = live.is_some_and(|p| {
            p.evidence == prepared.evidence
                && p.episode() == draft.episode
                && p.video_hash() == draft.video_hash
                && p.transcript().revision() == draft.transcript
                && p.transcript()
                    .cues()
                    .get(draft.cue)
                    .is_some_and(|c| c.start_ms == draft.time_ms)
        }) && media::path(root, &draft.path)
            .and_then(|p| media::hash(&p))
            .is_ok_and(|h| h == draft.output_hash);
        let _lease = self.lease(m, root, true)?;
        ensure!(
            self.thumbnail_record(m)?.as_ref() == Some(&saved),
            "Thumbnail changed in another window. Reload."
        );
        Ok(Some(draft))
    }
    pub fn thumbnail_select(
        &self,
        m: &Manager,
        root: &Path,
        prepared: &Prepared,
        candidate: &ThumbnailCandidate,
        filename: &str,
        expected_version: u64,
    ) -> Result<ThumbnailDraft> {
        ensure!(
            !filename.starts_with('.')
                && filename.ends_with(".png")
                && filename.len() <= 200
                && Path::new(filename).components().count() == 1
                && !filename.contains(['/', '\\', ':']),
            "Choose a visible PNG filename in the project"
        );
        ensure!(
            candidate.episode == prepared.episode()
                && candidate.evidence == prepared.evidence
                && prepared
                    .transcript()
                    .cues()
                    .get(candidate.cue)
                    .is_some_and(|c| c.start_ms == candidate.time_ms),
            "Candidate belongs to another cut or episode"
        );
        drop(self.lease(m, root, true)?);
        ensure!(
            self.episode_id(&prepared.sources().video)? == prepared.episode(),
            "Prepared cut belongs to another episode"
        );
        let canonical = root.canonicalize()?;
        let mut stage = tempfile::NamedTempFile::new_in(&canonical)?;
        stage.write_all(&candidate.png)?;
        stage.flush()?;
        stage.as_file().sync_all()?;
        ensure!(
            self.inspect(root, prepared.sources())?.evidence == candidate.evidence,
            "Media or transcript changed. Preview again."
        );
        let _lease = self.lease(m, root, false)?;
        self.ensure_editable(m)?;
        let current = self.thumbnail_record(m)?;
        ensure!(
            current.as_ref().map_or(0, |d| d.version) == expected_version,
            "Thumbnail changed in another window. Reload."
        );
        let version = expected_version
            .checked_add(1)
            .context("Thumbnail version exhausted")?;
        let mut draft = ThumbnailDraft {
            version,
            path: filename.into(),
            cue: candidate.cue,
            time_ms: candidate.time_ms,
            video_hash: candidate.video_hash().into(),
            current: true,
            episode: candidate.episode.clone(),
            transcript: prepared.transcript().revision().into(),
            output_hash: digest(&candidate.png),
        };
        stage
            .persist_noclobber(canonical.join(filename))
            .map_err(|e| e.error)
            .context("Cannot create thumbnail without overwriting")?;
        write(&self.thumbnail_file(m)?, &draft).with_context(|| {
            format!("Thumbnail {filename} was created, but its draft could not be saved")
        })?;
        draft.current = true;
        Ok(draft)
    }
}
