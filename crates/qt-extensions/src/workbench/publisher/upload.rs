//! Private-only publishing. All methods doing IO run on a blocking worker.
//! Session locations are private host state. Neither scripts nor UI receive them.
mod http;
mod oauth;
pub use oauth::connect;
#[cfg(any(test, all(feature = "publisher-loopback", debug_assertions)))]
mod mock;
#[cfg(all(feature = "publisher-loopback", debug_assertions))]
pub use oauth::connect_fixture;
#[cfg(test)]
mod tests;

use super::super::{Manager, digest, read, write};
use super::{Binding, Prepared, Record, Sources, media};
use anyhow::{Context, Result, ensure};
use http::Ack;
pub use http::YouTube;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const CHUNK: usize = 4 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct Channel {
    id: String,
    title: String,
    authority: String,
}
impl Channel {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn title(&self) -> &str {
        &self.title
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Withdrawn,
    Approved,
    Starting,
    Uploading,
    Reconciling,
    Verifying,
    Processing,
    Failed,
    Assets,
    CheckingCaptions,
    Verified,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Progress {
    // The enclosing job already persists the monotonic saved review version.
    #[serde(skip)]
    pub review_version: u64,
    pub phase: Phase,
    pub channel: String,
    pub revision: String,
    pub video_id: Option<String>,
    pub bytes: u64,
    pub total: u64,
    pub processing: Option<String>,
    pub privacy: Option<String>,
    pub thumbnail_pending: bool,
    pub captions_pending: bool,
    pub caption_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relocated: Option<Box<Sources>>,
    #[serde(default)]
    location_version: u64,
}

impl Progress {
    pub fn can_locate(&self) -> bool {
        !matches!(
            self.phase,
            Phase::Approved | Phase::Withdrawn | Phase::Starting
        )
    }

    /// Check the displayed files against this job without granting approval.
    pub fn matches_relocated(&self, prepared: &Prepared, record: &Record) -> bool {
        self.relocated.as_deref() == Some(prepared.sources())
            && self.review_version == record.version()
            && record.reviewed() == Some(self.revision.as_str())
            && prepared
                .relocated_revision(record)
                .is_ok_and(|v| v == self.revision)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    progress: Progress,
    package: String,
    generation: u64,
    version: u64,
    authority: String,
    session: Option<String>,
    caption_started: bool,
}

impl Job {
    fn read(path: &Path) -> Result<Option<Self>> {
        let mut job = read::<Option<Self>>(path)?;
        if let Some(j) = &mut job {
            j.progress.review_version = j.version;
        }
        Ok(job)
    }
}

pub struct Approval<'a> {
    pub channel: &'a Channel,
    pub revision: &'a str,
    pub version: u64,
}

fn stage(root: &Path, p: &Prepared) -> Result<(File, u64)> {
    let path = media::path(root, &p.sources().video)?;
    let mut source = File::open(path)?;
    let mut staged = tempfile::tempfile()?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        ensure!(size <= 8 * 1024 * 1024 * 1024, "Video too large");
        hash.update(&buf[..n]);
        staged.write_all(&buf[..n])?;
    }
    ensure!(
        size > 0 && format!("{:x}", hash.finalize()) == p.video_hash(),
        "Video changed during staging"
    );
    Ok((staged, size))
}

impl Binding {
    fn job_path(&self, m: &Manager) -> Result<PathBuf> {
        Ok(self.file(m)?.with_extension("private-upload.json"))
    }

    pub fn upload_progress(&self, m: &Manager, root: &Path) -> Result<Option<Progress>> {
        let _locks = self.lease(m, root, true)?;
        Ok(Job::read(&self.job_path(m)?)?.map(|j| j.progress))
    }

    /// Caller holds the exclusive project lease. Another window may have
    /// approved this release since the metadata form was opened.
    pub(super) fn ensure_editable(&self, m: &Manager) -> Result<()> {
        ensure!(
            Job::read(&self.job_path(m)?)?.is_none_or(|j| j.progress.phase == Phase::Withdrawn),
            "Private upload locks this review. Reload to inspect the job."
        );
        Ok(())
    }

    fn job_writer(m: &Manager, path: &Path) -> Result<super::super::WorkbenchLock> {
        m.lease(
            &format!("upload-{}", digest(path.to_string_lossy().as_bytes())),
            false,
        )
    }

    /// Persist a local cancellation before allowing new edits. A new saved
    /// version is required even if the replacement has identical media.
    pub fn withdraw_private(
        &self,
        m: &Manager,
        root: &Path,
        expected: &Progress,
    ) -> Result<Progress> {
        let path = self.job_path(m)?;
        let _writer = Self::job_writer(m, &path)?;
        let _locks = self.lease(m, root, false)?;
        let mut job = Job::read(&path)?.context("No approval to withdraw")?;
        ensure!(
            job.progress == *expected,
            "Upload changed. Reload before withdrawing."
        );
        let p = &mut job.progress;
        ensure!(
            p.phase == Phase::Approved
                && p.bytes == 0
                && p.video_id.is_none()
                && p.caption_id.is_none()
                && p.processing.is_none()
                && p.privacy.is_none()
                && job.session.is_none()
                && !job.caption_started,
            "Only an unstarted approval can be withdrawn."
        );
        let record: Record = read(&self.file(m)?)?;
        job.version = record.version().max(job.version);
        p.review_version = job.version;
        p.phase = Phase::Withdrawn;
        write(&path, &job)?;
        Ok(job.progress)
    }

    /// Change only the local readers for a started job. Never edit the review,
    /// stage a transfer, clear a receipt, or replace a resumable session here.
    pub fn locate_private(
        &self,
        m: &Manager,
        root: &Path,
        expected: &Progress,
        sources: &Sources,
    ) -> Result<(Progress, Prepared)> {
        let path = self.job_path(m)?;
        let _writer = Self::job_writer(m, &path)?;
        let mut job = Job::read(&path)?.context("No saved private upload")?;
        ensure!(
            job.progress == *expected
                && job.package == self.0.owner.digest
                && job.generation == self.0.generation,
            "Job or package changed. Reload before locating files."
        );
        ensure!(
            job.progress.can_locate() && (job.session.is_some() || job.progress.video_id.is_some()),
            "Locate files only for an existing session or video."
        );
        let (record, prepared) =
            self.reviewed_inputs(m, root, job.version, &job.progress.revision, Some(sources))?;
        let _locks = self.lease(m, root, false)?;
        let live: Record = read(&self.file(m)?)?;
        ensure!(
            live.version() == job.version && live.reviewed() == Some(&job.progress.revision),
            "Review changed. Reload the release."
        );
        job.progress.relocated =
            (record.sources() != Some(sources)).then(|| Box::new(sources.clone()));
        job.progress.location_version = job
            .progress
            .location_version
            .checked_add(1)
            .context("Location version exhausted")?;
        write(&path, &job)?;
        Ok((job.progress, prepared))
    }

    fn reviewed_inputs(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        revision: &str,
        relocated: Option<&Sources>,
    ) -> Result<(Record, Prepared)> {
        let record = self.load(m, root)?;
        ensure!(
            record.version() == version && record.reviewed() == Some(revision),
            "Saved review changed"
        );
        let original = record.sources().context("Missing reviewed files")?;
        let prepared = self.prepare(m, root, relocated.unwrap_or(original))?;
        if relocated.is_some() {
            ensure!(
                record.reviewed_episode() == Some(self.episode_id(&original.video)?.as_str())
                    && prepared.relocated_revision(&record)? == revision,
                "Release identity changed. Check the reviewed project and episode."
            );
        } else {
            ensure!(
                prepared.matches(&record) && prepared.revision(&record.metadata)? == revision,
                "Release changed. Prepare and review again."
            );
        }
        Ok((record, prepared))
    }

    /// The host must present the connected channel and exact saved review
    /// and call this only for the user's separate private-upload decision.
    pub fn approve_private(
        &self,
        m: &Manager,
        root: &Path,
        api: &YouTube,
        decision: Approval<'_>,
    ) -> Result<Progress> {
        let (record, prepared) =
            self.reviewed_inputs(m, root, decision.version, decision.revision, None)?;
        ensure!(
            decision.channel.id == record.metadata.channel
                && (!record.metadata.captions || api.captions),
            "Check channel and caption authorization"
        );
        let total = media::path(root, &prepared.sources().video)?
            .metadata()?
            .len();
        ensure!(
            api.channel()? == *decision.channel,
            "Connected channel changed"
        );
        let _locks = self.lease(m, root, false)?;
        let live: Record = read(&self.file(m)?)?;
        ensure!(
            live.version() == decision.version && live.reviewed() == Some(decision.revision),
            "Review changed during approval"
        );
        let path = self.job_path(m)?;
        if path.try_exists()? {
            let previous = Job::read(&path)?.context("Invalid private upload record")?;
            ensure!(
                previous.progress.phase == Phase::Withdrawn,
                "A private job already exists. Resume or reconcile it."
            );
            ensure!(
                decision.version > previous.version,
                "Save a new local review after withdrawing an approval."
            );
        }
        let job = Job {
            package: self.0.owner.digest.clone(),
            generation: self.0.generation,
            version: decision.version,
            authority: decision.channel.authority.clone(),
            session: None,
            caption_started: false,
            progress: Progress {
                review_version: decision.version,
                phase: Phase::Approved,
                channel: decision.channel.id.clone(),
                revision: decision.revision.to_owned(),
                video_id: None,
                bytes: 0,
                total,
                processing: None,
                privacy: None,
                thumbnail_pending: prepared.thumbnail_hash().is_some(),
                captions_pending: record.metadata.captions,
                caption_id: None,
                relocated: None,
                location_version: 0,
            },
        };
        write(&path, &job)?;
        Ok(job.progress)
    }

    /// The job lease serializes retries across windows. A separate project
    /// and package lease guards each remote write against stale authority.
    pub fn run_private(
        &self,
        m: &Manager,
        root: &Path,
        api: &YouTube,
        expected: &Progress,
        mut notify: impl FnMut(&Progress),
    ) -> Result<Progress> {
        let path = self.job_path(m)?;
        let _writer = Self::job_writer(m, &path)?;
        let mut job = Job::read(&path)?.context("Approve the private upload first")?;
        ensure!(
            job.progress.phase != Phase::Withdrawn && job.progress == *expected,
            "Upload changed. Reload and check the approval."
        );
        ensure!(
            job.package == self.0.owner.digest && job.generation == self.0.generation,
            "Publisher changed since approval"
        );
        let (record, p) = self.reviewed_inputs(
            m,
            root,
            job.version,
            &job.progress.revision,
            job.progress.relocated.as_deref(),
        )?;
        ensure!(
            record.metadata.channel == job.progress.channel
                && (!record.metadata.captions || api.captions),
            "Channel or caption permission changed"
        );
        let data = &record.metadata;
        let payload = json!({
            "snippet":{"title":data.copy.title,"description":p.description(data)?,"defaultLanguage":data.language},
            "status":{"privacyStatus":"private","selfDeclaredMadeForKids":data.made_for_kids,"containsSyntheticMedia":data.altered}
        });
        let persist = |job: &Job, notify: &mut dyn FnMut(&Progress)| -> Result<()> {
            write(&path, job)?;
            notify(&job.progress);
            Ok(())
        };
        let authorize = |job: &Job| -> Result<_> {
            let channel = api.channel()?;
            ensure!(
                channel.id == job.progress.channel && channel.authority == job.authority,
                "Authorized channel changed"
            );
            let locks = self.lease(m, root, true)?;
            let live: Record = read(&self.file(m)?)?;
            ensure!(
                live.version() == job.version && live.reviewed() == Some(&job.progress.revision),
                "Release approval is stale"
            );
            Ok(locks)
        };
        if job.progress.video_id.is_none() {
            let (mut file, total) = stage(root, &p)?;
            ensure!(total == job.progress.total, "Video length changed");
            let mime = match Path::new(&p.sources().video)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "webm" => "video/webm",
                "mov" => "video/quicktime",
                "mkv" => "video/x-matroska",
                _ => "video/mp4",
            };
            let mut query = true;
            if job.session.is_none() {
                ensure!(
                    job.progress.phase == Phase::Approved,
                    "Upload initiation is ambiguous. Reconcile before creating another video."
                );
                let _locks = authorize(&job)?;
                job.progress.phase = Phase::Starting;
                persist(&job, &mut notify)?;
                job.session = Some(api.start(&payload, total, mime)?);
                job.progress.phase = Phase::Uploading;
                persist(&job, &mut notify)?;
                query = false;
            }
            while job.progress.video_id.is_none() {
                let _locks = authorize(&job)?;
                let offset = job.progress.bytes;
                ensure!(offset <= total, "Invalid saved upload position");
                let mut body = vec![
                    0;
                    if query {
                        0
                    } else {
                        (total - offset).min(CHUNK as u64) as usize
                    }
                ];
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(&mut body)?;
                let end = offset + body.len() as u64;
                // Write ahead so loss of the final response is recoverable
                // using an empty PUT to this same session, never another POST.
                job.progress.phase = Phase::Reconciling;
                persist(&job, &mut notify)?;
                let session = job.session.as_deref().context("Missing upload session")?;
                match api.put(session, total, offset, body, mime)? {
                    Ack::Offset(next) => {
                        ensure!(
                            if query {
                                next >= offset
                            } else {
                                next > offset && next <= end
                            },
                            "Unexpected resumable offset"
                        );
                        job.progress.bytes = next;
                        job.progress.phase = Phase::Uploading;
                    }
                    Ack::Created(id) => {
                        ensure!(query || end == total, "Unexpected early completion");
                        job.progress.video_id = Some(id);
                        job.progress.bytes = total;
                        job.progress.phase = Phase::Verifying;
                        job.session = None;
                    }
                }
                persist(&job, &mut notify)?;
                query = false;
            }
        }

        let id = job
            .progress
            .video_id
            .clone()
            .context("Missing uploaded video ID")?;
        loop {
            let _locks = authorize(&job)?;
            job.progress.phase = Phase::Verifying;
            job.progress.privacy = None;
            job.progress.processing = None;
            persist(&job, &mut notify)?;
            let processing = api.verify(&id, &job.progress.channel, &payload)?;
            job.progress.processing = Some(processing.clone());
            job.progress.privacy = Some("private".into());
            if processing != "succeeded" {
                job.progress.phase = if processing == "processing" {
                    Phase::Processing
                } else {
                    Phase::Failed
                };
                persist(&job, &mut notify)?;
                return Ok(job.progress);
            }
            // Also recheck an existing receipt when the author requests a
            // fresh remote check. A missing track never authorizes a new POST.
            if !job.progress.thumbnail_pending
                && data.captions
                && (job.caption_started || job.progress.caption_id.is_some())
            {
                job.progress.phase = Phase::CheckingCaptions;
                job.progress.captions_pending = true;
                persist(&job, &mut notify)?;
                let track = api.check_captions(
                    &id,
                    &data.caption_language,
                    job.progress.caption_id.as_deref(),
                    &p,
                )?;
                job.progress.caption_id = Some(track);
                job.progress.captions_pending = false;
            }
            if !job.progress.thumbnail_pending && !job.progress.captions_pending {
                job.progress.phase = Phase::Verified;
                persist(&job, &mut notify)?;
                return Ok(job.progress);
            }
            job.progress.phase = Phase::Assets;
            persist(&job, &mut notify)?;
            if job.progress.thumbnail_pending {
                let thumb = media::path(root, &p.sources().thumbnail)?;
                let mut bytes = Vec::new();
                File::open(&thumb)?
                    .take(50 * 1024 * 1024 + 1)
                    .read_to_end(&mut bytes)?;
                ensure!(
                    p.thumbnail_hash() == Some(digest(&bytes).as_str()),
                    "Thumbnail changed"
                );
                api.thumbnail(
                    &id,
                    bytes,
                    thumb
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("png")),
                )?;
                job.progress.thumbnail_pending = false;
            } else {
                ensure!(
                    data.captions && !job.caption_started,
                    "Unexpected caption operation"
                );
                job.caption_started = true;
                job.progress.phase = Phase::CheckingCaptions;
                persist(&job, &mut notify)?;
                job.progress.caption_id = api.captions(&id, &data.caption_language, p.text())?;
                if job.progress.caption_id.is_none() {
                    job.caption_started = false;
                    job.progress.phase = Phase::Assets;
                    persist(&job, &mut notify)?;
                    anyhow::bail!(
                        "Caption rejected. Check permissions before resuming this video."
                    );
                }
            }
            persist(&job, &mut notify)?;
        }
    }
}
