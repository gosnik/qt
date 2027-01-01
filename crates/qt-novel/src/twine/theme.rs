//! SugarCube uses a restricted stylesheet grammar. Harlowe preserves native CSS.
//! Only reviewed publication and playback resolve local media on disk.
use crate::{TwinePassage, TwineSource};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
    path::Path,
};

const DATA: &str = "data:image/png;base64,";
const MAX: usize = 4 * 1024 * 1024;

/// Open reviewed media without following a substituted path component. On
/// Unix and Windows the leaf open uses the held parent. Unix also
/// rejects special files without blocking on a FIFO.
fn read_media(path: &Path) -> Result<Vec<u8>> {
    #[cfg(any(unix, windows))]
    let file = crate::book::anchored::Parent::open(path)?.read()?;
    #[cfg(not(any(unix, windows)))]
    let file = {
        crate::book::ensure_no_symlink_components(path)?;
        ensure!(path.is_file(), "Choose a regular media file");
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Choose a regular media file");
        file
    };
    let mut raw = Vec::new();
    file.take((MAX + 1) as u64).read_to_end(&mut raw)?;
    ensure!(raw.len() <= MAX, "Media file exceeds 4 MiB");
    Ok(raw)
}

impl TwinePassage {
    pub fn is_script(&self) -> bool {
        self.tags.iter().any(|tag| tag == "script")
    }
    pub fn is_stylesheet(&self) -> bool {
        self.tags.iter().any(|t| t == "stylesheet")
    }
    pub fn is_playable(&self) -> bool {
        self.name != "StoryInit" && !self.is_stylesheet()
    }
    /// SugarCube executes passages tagged `init` at startup. Other formats
    /// retain their own tag semantics.
    pub fn is_initialization_for(&self, format: crate::TwineFormat) -> bool {
        self.name == "StoryInit"
            || (format == crate::TwineFormat::SugarCube2373
                && self.tags.iter().any(|tag| tag == "init"))
    }
    pub fn is_playable_for(&self, format: crate::TwineFormat) -> bool {
        self.is_playable() && !self.is_initialization_for(format)
    }
    pub fn within_preview_limit(&self) -> bool {
        self.body.len() <= self.body_limit()
    }
    pub fn body_limit(&self) -> usize {
        if self.is_stylesheet() { MAX } else { 65536 }
    }
}

#[derive(PartialEq, Eq)]
pub struct SugarCubeTheme {
    revision: [u8; 32],
    assets: BTreeMap<String, [u8; 32]>,
    // Distinct source members may share a relative URL and initial bytes.
    playback_files: BTreeMap<std::path::PathBuf, [u8; 32]>,
    pub(super) css: String,
    pub(super) images: BTreeMap<String, String>,
    previews: Vec<(String, image::RgbaImage)>,
}
impl SugarCubeTheme {
    /// For an already launched, immutable player only. Launch and publication
    /// still rebuild and compare the complete review, including unsaved edits.
    pub fn check_playback_files(&self, source: &TwineSource, path: &Path) -> Result<()> {
        ensure!(source.matches_disk(path)?, "Story changed. Review again.");
        for (file, expected) in &self.playback_files {
            let actual: [u8; 32] = Sha256::digest(read_media(file)?).into();
            ensure!(&actual == expected, "Story assets changed. Review again.");
        }
        Ok(())
    }

    pub(crate) fn asset_fingerprint(&self) -> Result<String> {
        Ok(crate::writer_profile::digest(&serde_json::to_string(
            &self.assets,
        )?))
    }

    pub fn previews(&self) -> &[(String, image::RgbaImage)] {
        &self.previews
    }
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.assets.keys().map(String::as_str)
    }
}

impl TwineSource {
    pub fn review_theme(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
    ) -> Result<SugarCubeTheme> {
        ensure!(
            self.format() == crate::TwineFormat::SugarCube2373,
            "Expected SugarCube 2.37.3"
        );
        let draft = self.edited_twee(edits)?;
        ensure!(
            self.matches_disk(source)?,
            "Source changed on disk. Use Reimport changes before reviewing assets."
        );
        draft.theme(Some(source))
    }
    pub(crate) fn validate_theme(&self) -> Result<()> {
        self.theme(None).map(|_| ())
    }
    pub(super) fn theme(&self, source: Option<&Path>) -> Result<SugarCubeTheme> {
        let mut result = SugarCubeTheme {
            revision: Sha256::digest(self.original().as_bytes()).into(),
            assets: BTreeMap::new(),
            playback_files: BTreeMap::new(),
            css: String::new(),
            images: BTreeMap::new(),
            previews: Vec::new(),
        };
        self.inline_images(&mut result, source)?;
        let mut sheets = self.passages().iter().filter(|p| p.is_stylesheet());
        let Some(sheet) = sheets.next() else {
            return Ok(result);
        };
        ensure!(
            sheets.next().is_none() && sheet.tags == ["stylesheet"] && sheet.name != "StoryInit",
            "Use one dedicated stylesheet passage"
        );
        ensure!(sheet.within_preview_limit(), "Stylesheet exceeds 4 MiB");
        let css = sheet.body.as_str();

        let color = Regex::new(r"^#[a-fA-F0-9]{3}(?:[a-fA-F0-9]{3})?$")?;
        let path =
            Regex::new(r"^[a-zA-Z0-9_-][a-zA-Z0-9_.-]*(?:/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*)*\.png$")?;
        let mut remaining = css;
        let mut count = 0;
        let mut cursor = 0;
        while !remaining.trim().is_empty() {
            let (selector, rest) = remaining.split_once('{').context("Expected a CSS rule")?;
            ensure!(
                matches!(
                    selector.trim(),
                    "body"
                        | "body .passage"
                        | "#story"
                        | "#passages"
                        | ".passage"
                        | ".passage a"
                        | "a"
                ),
                "Unsupported story selector"
            );
            let (props, tail) = rest.split_once('}').context("Unclosed CSS rule")?;
            remaining = tail;
            let mut props = props.trim();
            while !props.is_empty() {
                let end = props
                    .match_indices(';')
                    .find(|(i, _)| !props[..*i].ends_with("data:image/png"))
                    .map_or(props.len(), |(i, _)| i);
                let prop = props[..end].trim();
                props = props[end..].trim_start_matches(';').trim_start();
                if prop.is_empty() {
                    continue;
                }
                let (key, value) = prop.split_once(':').context("Expected a CSS declaration")?;
                let value = value.trim();
                match key.trim() {
                    "color" | "background-color" => {
                        ensure!(color.is_match(value), "Use #rgb or #rrggbb colors")
                    }
                    "background-size" => ensure!(
                        matches!(value, "cover" | "contain" | "auto"),
                        "Unsupported background size"
                    ),
                    "background-repeat" => ensure!(
                        matches!(value, "no-repeat" | "repeat"),
                        "Unsupported background repeat"
                    ),
                    "background-image" => {
                        count += 1;
                        ensure!(count <= 8, "Use up to eight PNG backgrounds");
                        let url = value
                            .strip_prefix("url(\"")
                            .and_then(|s| s.strip_suffix("\")"))
                            .context("Use url(\"art/image.png\")")?;
                        let offset = url.as_ptr() as usize - css.as_ptr() as usize;
                        result.css.push_str(&css[cursor..offset]);
                        cursor = offset + url.len();
                        if let Some(payload) = url.strip_prefix(DATA) {
                            let raw = STANDARD.decode(payload)?;
                            result.embed(&raw, format!("Embedded PNG {count}"))?;
                        } else {
                            ensure!(
                                url.len() <= 256 && path.is_match(url),
                                "Choose a visible relative PNG beside the story"
                            );
                            if let Some(original) = source {
                                let raw = self.read_png(sheet, original, url, &mut result)?;
                                result.embed(&raw, url.into())?;
                            } else {
                                result.assets.insert(url.into(), [0; 32]);
                                result.css.push_str(url);
                            }
                        }
                        ensure!(result.css.len() <= MAX, "Packaged stylesheet exceeds 4 MiB");
                    }
                    _ => anyhow::bail!("Unsupported CSS property. Use colors and PNG backgrounds."),
                }
            }
        }
        result.css.push_str(&css[cursor..]);
        ensure!(result.css.len() <= MAX, "Packaged stylesheet exceeds 4 MiB");
        Ok(result)
    }
}

impl SugarCubeTheme {
    fn embed(&mut self, raw: &[u8], name: String) -> Result<()> {
        let encoded = self.png(raw, name)?;
        self.css.push_str(&encoded);
        Ok(())
    }
    fn png(&mut self, raw: &[u8], name: String) -> Result<String> {
        let mut reader = ImageReader::with_format(Cursor::new(raw), ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode()?.to_rgba8();
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png)?;
        ensure!(png.position() <= MAX as u64, "Normalized PNG exceeds 4 MiB");
        let encoded = format!("{DATA}{}", STANDARD.encode(png.into_inner()));
        let thumb = image::DynamicImage::ImageRgba8(image)
            .thumbnail(164, 92)
            .into_rgba8();
        self.previews.push((name, thumb));
        Ok(encoded)
    }
}

// Harlowe owns its stylesheet language. Only static local media references
// enter the host file reader. Other resources remain browser dependencies.
impl TwineSource {
    pub(super) fn harlowe_media(&mut self, source: &Path) -> Result<SugarCubeTheme> {
        let mut review = SugarCubeTheme {
            revision: Sha256::digest(self.original().as_bytes()).into(),
            assets: BTreeMap::new(),
            playback_files: BTreeMap::new(),
            css: String::new(),
            images: BTreeMap::new(),
            previews: Vec::new(),
        };
        let css_url = Regex::new(r#"(?i)\burl\(\s*(?:"([^"]+)"|'([^']+)'|([^'"()\s]+))\s*\)"#)?;
        let src = Regex::new(
            r#"(?i)<(?:img|audio|source)(?:\s+[^\s"'<>/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>]+))?)*?\s+src\s*=\s*(?:"([^"]+)"|'([^']+)')"#,
        )?;
        let path = Regex::new(
            r"^[a-zA-Z0-9_-][a-zA-Z0-9_.-]*(?:/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*)*\.(?:png|wav)$",
        )?;
        let mut total = 0usize;
        for i in 0..self.passages.len() {
            let p = &self.passages[i];
            if p.is_script() {
                continue;
            }
            let sheet = p.is_stylesheet();
            let pattern = if sheet { &css_url } else { &src };
            let mut body = String::new();
            let mut cursor = 0;
            for m in pattern.captures_iter(&p.body) {
                let Some(value) = m.iter().skip(1).flatten().next() else {
                    continue;
                };
                let url = value.as_str();
                if !url.starts_with("data:") && !url.contains("://") {
                    ensure!(
                        !url.starts_with('/')
                            && !url.contains('\\')
                            && !url
                                .split('/')
                                .any(|part| part.starts_with('.') && part != "."),
                        "Media must stay in a visible story folder: {url}"
                    );
                }
                if !path.is_match(url) {
                    continue;
                }
                ensure!(
                    url.len() <= 256 && review.assets.len() < 32,
                    "Too many media files or path too long"
                );
                let file = self
                    .source_file(&p.name)
                    .unwrap_or(source)
                    .parent()
                    .context("Missing story directory")?
                    .join(url);
                let raw =
                    read_media(&file).with_context(|| format!("Reading story media: {url}"))?;
                let digest = Sha256::digest(&raw).into();
                review.playback_files.insert(file, digest);
                if let Some(previous) = review.assets.insert(url.to_owned(), digest) {
                    ensure!(previous == digest, "Different assets share a name: {url}");
                }
                let data = if url.ends_with(".png") {
                    review.png(&raw, url.into())?
                } else {
                    pcm_wave(&raw)?
                };
                total += data.len();
                ensure!(total <= 12 * 1024 * 1024, "Packaged media exceeds 12 MiB");
                body.push_str(&p.body[cursor..value.start()]);
                body.push_str(&data);
                cursor = value.end();
            }
            body.push_str(&p.body[cursor..]);
            if sheet {
                if !review.css.is_empty() {
                    review.css.push('\n');
                }
                // HTML parses the style element as raw text even inside CSS strings.
                review.css.push_str(&body.replace("</", r"<\/"));
                ensure!(review.css.len() <= MAX, "Packaged stylesheet exceeds 4 MiB");
            } else if cursor > 0 {
                ensure!(
                    body.len() <= p.body_limit(),
                    "Embedded media exceeds passage limit in {}",
                    p.name
                );
                self.passages[i].body = body;
            }
        }
        Ok(review)
    }
}

// Accept canonical PCM only. Omit arbitrary metadata and trailing chunks.
fn pcm_wave(raw: &[u8]) -> Result<String> {
    ensure!(
        raw.len() >= 44
            && &raw[..4] == b"RIFF"
            && &raw[8..16] == b"WAVEfmt "
            && raw[16..22] == [16, 0, 0, 0, 1, 0]
            && &raw[36..40] == b"data",
        "Expected a PCM WAV file"
    );
    let size = u32::from_le_bytes(raw[40..44].try_into()?) as usize;
    ensure!(
        size == raw.len() - 44
            && u32::from_le_bytes(raw[4..8].try_into()?) as usize == raw.len() - 8,
        "Invalid WAV size"
    );
    Ok(format!("data:audio/wav;base64,{}", STANDARD.encode(raw)))
}

/// The single image form supported by native SugarCube preview. The parser
/// and reviewed exporter share the same token boundaries.
pub(crate) fn inline_png(input: &str) -> Result<(&str, &str)> {
    let (url, rest) = input
        .strip_prefix("[img[")
        .and_then(|s| s.split_once("]]"))
        .context("Expected [img[art/file.png]]")?;
    if let Some(data) = url.strip_prefix(DATA) {
        ensure!(
            !data.is_empty()
                && data
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')),
            "Invalid embedded PNG"
        );
    } else {
        ensure!(
            url.len() <= 256
                && url.ends_with(".png")
                && url.split('/').all(|part| !part.is_empty()
                    && !part.starts_with('.')
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))),
            "Use a visible relative PNG path without links or expressions."
        );
    }
    Ok((url, rest))
}

impl SugarCubeTheme {
    fn pin_image(&mut self, name: &str, raw: &[u8]) -> Result<()> {
        let hash = Sha256::digest(raw).into();
        if let Some(previous) = self.assets.insert(name.into(), hash) {
            ensure!(
                previous == hash,
                "Different images share the same path: {name}"
            );
        }
        Ok(())
    }
}
impl TwineSource {
    pub fn needs_sugarcube_review(&self, edits: &BTreeMap<String, String>) -> bool {
        self.passages()
            .iter()
            .any(|p| p.is_stylesheet() || edits.get(&p.name).unwrap_or(&p.body).contains("[img["))
    }

    fn read_png(
        &self,
        passage: &TwinePassage,
        original: &Path,
        url: &str,
        review: &mut SugarCubeTheme,
    ) -> Result<Vec<u8>> {
        let file = self
            .source_file(&passage.name)
            .unwrap_or(original)
            .parent()
            .context("Missing story directory")?
            .join(url);
        let raw = read_media(&file).with_context(|| format!("Reading PNG: {url}"))?;
        review.pin_image(url, &raw)?;
        review.playback_files.insert(file, review.assets[url]);
        Ok(raw)
    }

    fn inline_images(&self, review: &mut SugarCubeTheme, source: Option<&Path>) -> Result<()> {
        let mut count = 0;
        for passage in self
            .passages()
            .iter()
            .filter(|p| p.is_playable() && p.body.contains("[img["))
        {
            ensure!(
                passage.within_preview_limit(),
                "Image passage exceeds 64 KiB"
            );
            let mut rest = passage.body.as_str();
            let mut body = String::new();
            while let Some(i) = rest.find("[img[") {
                count += 1;
                ensure!(count <= 8, "Use up to eight inline PNG images");
                body.push_str(&rest[..i]);
                let (url, tail) = inline_png(&rest[i..])?;
                rest = tail;
                let embedded = if let Some(data) = url.strip_prefix(DATA) {
                    review.png(
                        &STANDARD.decode(data)?,
                        format!("Embedded passage image {count}"),
                    )?
                } else if let Some(original) = source {
                    let raw = self.read_png(passage, original, url, review)?;
                    review.png(&raw, url.into())?
                } else {
                    // Native preview checks paths without touching local files.
                    url.to_owned()
                };
                ensure!(
                    body.len() + embedded.len() + 7 <= passage.body_limit(),
                    "Embedded PNG exceeds the 64 KiB passage limit"
                );
                body.push_str("[img[");
                body.push_str(&embedded);
                body.push_str("]]");
            }
            body.push_str(rest);
            ensure!(
                body.len() <= passage.body_limit(),
                "Embedded image passage exceeds 64 KiB"
            );
            review.images.insert(passage.name.clone(), body);
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod media_tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn media_reads_reject_linked_components_and_oversized_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let dir = root.join("art");
        fs::create_dir(&dir)?;
        let file = dir.join("image.png");
        fs::write(&file, b"media")?;
        assert_eq!(read_media(&file)?, b"media");

        let leaf_link = dir.join("linked.png");
        symlink(&file, &leaf_link)?;
        assert!(read_media(&leaf_link).is_err());
        let dir_link = root.join("linked-art");
        symlink(&dir, &dir_link)?;
        assert!(read_media(&dir_link.join("image.png")).is_err());
        assert!(read_media(&dir).is_err());

        fs::File::create(&file)?.set_len((MAX + 1) as u64)?;
        assert!(read_media(&file).is_err());
        Ok(())
    }
}
