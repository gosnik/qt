//! Local, three-card Instagram release. Work on a blocking thread.
//! No account connection or publication authority is granted by preparing files.
use super::{digest, local_media};
use anyhow::{Context, Result, ensure};
use image::{
    DynamicImage, ImageDecoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
    imageops::FilterType,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

mod campaigns;
pub mod finish;
pub mod guides;
pub mod outline;
pub mod publication;
pub mod reel;
pub mod story;
pub use campaigns::Campaign;
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Card {
    pub source: String,
    pub alt: String,
    /// Private working note. Never included in publication payloads.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    /// Position across available crop travel, in thousandths.
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq, Default)]
pub struct Draft {
    pub brief: String,
    pub account: String,
    pub caption: String,
    pub disclosure: String,
    pub cards: [Card; 3],
}

struct Photo {
    source_hash: String,
    jpeg: Vec<u8>,
}

pub struct Prepared {
    draft: Draft,
    photos: [Photo; 3],
    revision: String,
}

fn input(root: &Path, card: &Card) -> Result<Vec<u8>> {
    const LIMIT: u64 = 20 * 1024 * 1024;
    let file = local_media::open_source(root, &card.source)?;
    ensure!(file.metadata()?.len() <= LIMIT, "JPEG exceeds 20 MiB");
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "JPEG exceeds 20 MiB");
    Ok(bytes)
}

fn prepare_photo(root: &Path, card: &Card) -> Result<Photo> {
    ensure!(card.x <= 1000 && card.y <= 1000, "Crop outside photo");
    let bytes = input(root, card)?;
    let image = decode_photo(&bytes)?;
    encode_crop(&bytes, image, card.x, card.y, (1, 1))
}

fn decode_photo(bytes: &[u8]) -> Result<DynamicImage> {
    let mut decoder = JpegDecoder::new(Cursor::new(bytes)).context("Select a JPEG photo")?;
    let (width, height) = decoder.dimensions();
    ensure!(
        width.min(height) >= 320 && u64::from(width) * u64::from(height) <= 32_000_000,
        "Choose a JPEG at least 320 pixels on each side and at most 32 megapixels"
    );
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn encode_crop(
    bytes: &[u8],
    image: DynamicImage,
    x: u16,
    y: u16,
    (w, h): (u32, u32),
) -> Result<Photo> {
    ensure!(x <= 1000 && y <= 1000, "Crop outside photo");
    let units = (image.width() / w).min(image.height() / h);
    let width = w * units;
    let height = h * units;
    let crop = image.crop_imm(
        (image.width() - width) * u32::from(x) / 1000,
        (image.height() - height) * u32::from(y) / 1000,
        width,
        height,
    );
    let scaled = if width > 1080 {
        crop.resize_exact(1080, 1080 / w * h, FilterType::Lanczos3)
    } else {
        crop
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&scaled.into_rgb8())?;
    Ok(Photo {
        source_hash: digest(bytes),
        jpeg,
    })
}

pub fn prepare(root: &Path, draft: &Draft) -> Result<Prepared> {
    validate_purposes(draft)?;
    for field in [
        &draft.brief,
        &draft.account,
        &draft.caption,
        &draft.disclosure,
    ]
    .into_iter()
    .chain(draft.cards.iter().map(|c| &c.alt))
    {
        ensure!(
            !field.trim().is_empty() && field.len() <= 16 * 1024 && !field.contains('\0'),
            "Complete the brief, destination, disclosure, caption and all three descriptions"
        );
    }
    let [a, b, c] = &draft.cards;
    let photos = [
        prepare_photo(root, a)?,
        prepare_photo(root, b)?,
        prepare_photo(root, c)?,
    ];
    let hashes = photos.each_ref().map(|p| (&p.source_hash, digest(&p.jpeg)));
    let revision = digest(&serde_json::to_vec(&(
        "instagram.carousel.v1",
        root.canonicalize()?,
        draft,
        hashes,
    ))?);
    Ok(Prepared {
        draft: draft.clone(),
        photos,
        revision,
    })
}

fn prepare_campaign(root: &Path, draft: &Draft, campaign: Option<&str>) -> Result<Prepared> {
    let mut prepared = prepare(root, draft)?;
    if let Some(key) = campaign {
        prepared.revision = digest(&serde_json::to_vec(&(
            "instagram.carousel.campaign.v1",
            key,
            &prepared.revision,
        ))?);
    }
    Ok(prepared)
}

fn validate_purposes(draft: &Draft) -> Result<()> {
    for card in &draft.cards {
        ensure!(
            card.purpose.len() <= 16 * 1024 && !card.purpose.contains('\0'),
            "Card purpose must be at most 16 KiB and contain no NUL"
        );
    }
    Ok(())
}

impl Prepared {
    pub fn revision(&self) -> &str {
        &self.revision
    }
    pub fn jpeg(&self, index: usize) -> Option<&[u8]> {
        self.photos.get(index).map(|p| p.jpeg.as_slice())
    }
    pub fn draft(&self) -> &Draft {
        &self.draft
    }

    /// Rebuild the reviewed revision before exporting to a new directory.
    fn export(
        root: &Path,
        draft: &Draft,
        campaign: Option<&str>,
        reviewed: &str,
    ) -> Result<PathBuf> {
        let root = root.canonicalize()?;
        let prepared = prepare_campaign(&root, draft, campaign)?;
        ensure!(
            prepared.revision == reviewed,
            "Project or images changed. Review again."
        );
        prepared.write_export(&root)
    }
    fn write_export(&self, root: &Path) -> Result<PathBuf> {
        let reviewed = self.revision();
        let output = root.join(format!("carousel-{reviewed}"));
        let stage = tempfile::Builder::new()
            .prefix(".carousel-")
            .tempdir_in(root)?;
        let write = |name: &str, content: &[u8]| -> Result<()> {
            let mut f = fs::File::create_new(stage.path().join(name))?;
            f.write_all(content)?;
            f.sync_all()?;
            Ok(())
        };
        for (i, p) in self.photos.iter().enumerate() {
            write(&format!("{:02}.jpg", i + 1), &p.jpeg)?;
        }
        write("caption.txt", self.draft.caption.as_bytes())?;
        write(
            "alt.json",
            &serde_json::to_vec_pretty(&self.draft.cards.each_ref().map(|c| &c.alt))?,
        )?;
        let manifest = serde_json::json!({"revision":reviewed,"account":self.draft.account,"disclosure":self.draft.disclosure,"sha256":self.photos.each_ref().map(|p|digest(&p.jpeg))});
        write("release.json", &serde_json::to_vec_pretty(&manifest)?)?;
        // Windows publishes the synced files via a write-through move.
        #[cfg(not(windows))]
        super::archive::sync_directory(stage.path())?;
        super::archive::publish_no_replace(stage.path(), &output)
            .context("Cannot export over an existing carousel")?;
        let _ = stage.keep();
        #[cfg(not(windows))]
        super::archive::sync_directory(root)?;
        Ok(output)
    }
}

use super::{Manager, Selection, SurfaceKind, Workbench, read, write};

#[derive(Clone, Debug)]
pub struct Binding(local_media::Access, Option<String>);
impl Workbench {
    pub fn instagram_binding(&self) -> Option<&Binding> {
        self.instagram.as_ref()
    }
}

impl Default for Card {
    fn default() -> Self {
        Self {
            source: String::new(),
            alt: String::new(),
            purpose: String::new(),
            x: 500,
            y: 500,
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Record {
    pub draft: Draft,
    pub version: u64,
    pub reviewed: Option<String>,
}

impl Binding {
    pub(super) fn new(path: &Path, state: &Selection, id: &str, view: &str) -> Self {
        Self(local_media::Access::new(path, state, id, view), None)
    }
    pub fn view(&self) -> &str {
        self.0.view()
    }
    pub fn load(&self, m: &Manager, root: &Path) -> Result<Record> {
        let _locks = self.lease(m, root, true)?;
        read(&self.file(m)?)
    }
    /// Pin the current project, package and draft while scheduling or receiving
    /// an isolated text request. Never hold this lease across a network await.
    pub fn with_current_draft<T>(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        work: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _locks = self.lease(m, root, true)?;
        let current: Record = read(&self.file(m)?)?;
        ensure!(
            current.version == version,
            "Carousel changed. Reload and preview the request again."
        );
        work()
    }

    pub fn preview(&self, m: &Manager, root: &Path, draft: &Draft) -> Result<Prepared> {
        drop(self.lease(m, root, true)?);
        let result = self.prepare(root, draft)?;
        drop(self.lease(m, root, true)?);
        Ok(result)
    }
    pub fn save(
        &self,
        m: &Manager,
        root: &Path,
        draft: &Draft,
        version: u64,
        review: Option<&str>,
    ) -> Result<Record> {
        validate_purposes(draft)?;
        if let Some(revision) = review {
            ensure!(
                self.preview(m, root, draft)?.revision() == revision,
                "Images or copy changed. Preview again."
            );
        }
        let _locks = self.lease(m, root, false)?;
        let file = self.file(m)?;
        let old: Record = read(&file)?;
        ensure!(
            old.version == version,
            "Carousel changed in another window. Reload first."
        );
        let record = Record {
            version: version.checked_add(1).context("Version exhausted")?,
            draft: draft.clone(),
            reviewed: review.map(str::to_owned),
        };
        ensure!(
            serde_json::to_vec_pretty(&record)?.len() <= 512 * 1024,
            "Draft too large"
        );
        write(&file, &record)?;
        Ok(record)
    }
    pub fn export(&self, m: &Manager, root: &Path, version: u64) -> Result<PathBuf> {
        let _locks = self.lease(m, root, true)?;
        let saved: Record = read(&self.file(m)?)?;
        ensure!(version == saved.version, "Reload the changed carousel");
        let revision = saved.reviewed.context("Review the carousel first")?;
        Prepared::export(root, &saved.draft, self.1.as_deref(), &revision)
    }
}
