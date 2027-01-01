//! Local derivative review records cannot be submitted to the episode upload API.
use super::*;
use crate::workbench::publisher::{Metadata, media, release};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Asset {
    pub file: String,
    pub sha256: String,
    pub language: Option<String>,
    pub source: String,
    pub episode: String,
    pub review: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    entry: String,
    origin: String,
    version: u64,
    package: String,
    generation: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub asset: Asset,
    pub revision: String,
    pub saved_at: u64,
    pub metadata: Metadata,
    pub target_video: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Derivative {
    asset: Option<Asset>,
    pub metadata: Metadata,
    pub target_video: String,
    version: u64,
    #[serde(skip)]
    pub needs_save: bool,
    reviewed: Option<String>,
    receipts: Vec<Receipt>,
}

impl Derivative {
    pub fn asset(&self) -> Option<&Asset> {
        self.asset.as_ref()
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn receipts(&self) -> &[Receipt] {
        &self.receipts
    }
    pub fn reviewed(&self) -> bool {
        self.reviewed
            .as_ref()
            .is_some_and(|r| self.revision().as_ref().ok() == Some(r))
    }
    pub fn revision(&self) -> Result<String> {
        let asset = self.asset().context("Choose an approved export")?;
        let data = &self.metadata;
        ensure!(
            data.copy.chapters.is_empty() && !data.captions && data.caption_language.is_empty(),
            "Review one derivative at a time"
        );
        if let Some(language) = &asset.language {
            ensure!(
                self.target_video.len() <= 128
                    && !self.target_video.is_empty()
                    && self
                        .target_video
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
                "Enter the target video ID"
            );
            ensure!(
                &data.language == language,
                "Language must match the exported track"
            );
            ensure!(
                data.copy.description.is_empty()
                    && data.credits.is_empty()
                    && data.made_for_kids.is_none()
                    && data.altered.is_none(),
                "Only track metadata can be reviewed here"
            );
            release::validate_destination(data)?;
        } else {
            ensure!(
                self.target_video.is_empty(),
                "Review a new private video without an existing video ID"
            );
            release::validate_metadata(data)?;
            let mut description = data.copy.description.clone();
            if !data.credits.is_empty() {
                if !description.is_empty() {
                    description.push_str("\n\n");
                }
                description.push_str("Credits\n");
                description.push_str(&data.credits);
            }
            ensure!(
                !description.contains(['<', '>', '\0']) && description.chars().count() <= 5000,
                "Check description and credits"
            );
        }
        Ok(digest(&serde_json::to_vec(&(
            "qt.derivative-release.v1",
            asset,
            data,
            &self.target_video,
        ))?))
    }
}

impl Binding {
    fn derivative_file(&self, m: &Manager, id: &str) -> Result<PathBuf> {
        Ok(self
            .project_file(m)?
            .with_extension(format!("release-{}.json", digest(id.as_bytes()))))
    }

    // Read with the current project and package lease. The entry digest includes
    // the original video, script, transcript, beat and author-approved plan.
    fn derivative_asset(&self, m: &Manager, id: &str) -> Result<(Entry, Asset)> {
        let library: Library = read(&self.project_file(m)?.with_extension("series.json"))?;
        let e = library.entry(id, library.version)?;
        let origin = digest(&serde_json::to_vec(e)?);
        let (file, sha256, language, version, start_ms, end_ms) = match e.draft.kind {
            Kind::Caption | Kind::Localization => {
                let t = self.stored_track(m, id, &origin)?;
                ensure!(
                    t.approved.as_ref() == Some(&t.revision()?),
                    "Approve and export the current caption track first"
                );
                (
                    t.export_name()?,
                    digest(t.text.as_bytes()),
                    Some(t.language),
                    t.version,
                    e.start_ms,
                    e.end_ms,
                )
            }
            Kind::Short | Kind::Opening => {
                let (_, c) = self.clip_state(m, id)?;
                ensure!(c.approved, "Approve and export the current segment first");
                (
                    c.export_name(e.draft.kind)?,
                    c.output_hash().to_owned(),
                    None,
                    c.version,
                    c.start_ms,
                    c.end_ms,
                )
            }
            _ => anyhow::bail!("Choose a video or caption derivative"),
        };
        Ok((
            e.clone(),
            Asset {
                file,
                sha256,
                language,
                version,
                start_ms,
                end_ms,
                entry: id.into(),
                origin,
                source: e.sources.video.clone(),
                episode: e.episode.clone(),
                review: e.draft.review,
                package: self.0.owner.digest.clone(),
                generation: self.0.generation,
            },
        ))
    }

    fn live_derivative(&self, m: &Manager, root: &Path, id: &str) -> Result<Asset> {
        let (entry, asset) = {
            let _locks = self.lease(m, root, true)?;
            self.derivative_asset(m, id)?
        };
        self.check_origin(m, root, &entry)?;
        let path = media::path(root, &asset.file)
            .with_context(|| format!("Export {} first", asset.file))?;
        ensure!(
            media::hash(&path)? == asset.sha256,
            "Exported file changed. Check the approved copy."
        );
        Ok(asset)
    }

    pub fn open_derivative(&self, m: &Manager, root: &Path, id: &str) -> Result<Derivative> {
        let asset = self.live_derivative(m, root, id)?;
        let _locks = self.lease(m, root, true)?;
        ensure!(
            self.derivative_asset(m, id)?.1 == asset,
            "Derivative changed. Reopen it."
        );
        let mut record: Derivative = read(&self.derivative_file(m, id)?)?;
        if record.asset() != Some(&asset) {
            record.needs_save = true;
            record.reviewed = None;
            if let Some(language) = &asset.language {
                record.metadata.language.clone_from(language);
            }
            record.asset = Some(asset);
        }
        Ok(record)
    }

    pub fn save_derivative(
        &self,
        m: &Manager,
        root: &Path,
        draft: &Derivative,
        approve: bool,
    ) -> Result<Derivative> {
        let asset = draft.asset().context("Open an approved export first")?;
        let id = &asset.entry;
        ensure!(
            self.live_derivative(m, root, id)? == *asset,
            "Export changed. Reopen the release."
        );
        let _locks = self.lease(m, root, false)?;
        ensure!(
            self.derivative_asset(m, id)?.1 == *asset,
            "Derivative changed. Reopen it."
        );
        let path = self.derivative_file(m, id)?;
        let mut next: Derivative = read(&path)?;
        ensure!(
            next.version == draft.version,
            "Release changed in another window. Reopen it."
        );
        if approve {
            let revision = draft.revision()?;
            ensure!(
                next.asset() == Some(asset) && next.revision()? == revision && !next.reviewed(),
                "Save the exact draft before marking it reviewed"
            );
            next.receipts.push(Receipt {
                asset: asset.clone(),
                revision: revision.clone(),
                saved_at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
                metadata: draft.metadata.clone(),
                target_video: draft.target_video.clone(),
            });
            next.reviewed = Some(revision);
        } else {
            next.asset = Some(asset.clone());
            next.metadata.clone_from(&draft.metadata);
            next.target_video.clone_from(&draft.target_video);
            next.reviewed = None;
        }
        next.version = next.version.checked_add(1).context("Version exhausted")?;
        write(&path, &next)?;
        Ok(next)
    }
}
