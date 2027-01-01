//! Author-approved Writer Style guidance, kept private to one project.
//!
//! This is deliberately independent of `novel.json`: an ordinary Markdown
//! project can opt into Writer Style without becoming a managed manuscript.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::book::{atomic_write, ensure_no_symlink_components, sync_directory};

mod corrections;
pub use corrections::*;

pub(crate) const PROFILE: &str = ".qt/novelist/writer-style.json";
const MAX_NOTES: usize = 16 * 1024;
const MAX_SOURCES: usize = 256;
const MAX_LABEL: usize = 512;
const MAX_SUMMARY: usize = 4 * 1024;
const MAX_PATH: usize = 1024;

/// A link from one approved line of guidance to the exact cited characters.
/// Only hashes are retained for the quotation and the guidance line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub provider: String,
    pub model: String,
    pub avoid: bool,
    pub note_digest: String,
    pub span: [usize; 2],
    pub quote_digest: String,
}
impl Citation {
    pub fn note<'a>(&self, preserve: &'a str, avoid: &'a str) -> Option<&'a str> {
        let notes = if self.avoid { avoid } else { preserve };
        notes
            .lines()
            .find(|line| digest(line.trim()) == self.note_digest)
    }
}

/// Source-level evidence for an approved style observation. Excerpts belong to
/// the analysis session, not the approved project profile.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub path: PathBuf,
    pub label: String,
    pub digest: String,
    #[serde(default)]
    pub document_digest: String,
    pub selection: Option<[usize; 2]>,
    pub summary: String,
    #[serde(default)]
    pub analyzer: String,
    #[serde(default)]
    pub scene: Option<String>,
    #[serde(default)]
    pub artifact: Option<String>,
    #[serde(default)]
    pub citations: Vec<Citation>,
}

impl Evidence {
    /// Ranges use editor character indices. Never clamp a stale citation to
    /// another part of the document.
    pub fn matches(&self, text: &str, citation: Option<&Citation>) -> bool {
        if digest(text) != self.document_digest {
            return false;
        }
        let matches_span = |[start, end]: [usize; 2], expected: &str| {
            if end <= start {
                return false;
            }
            let part: String = text.chars().skip(start).take(end - start).collect();
            part.chars().count() == end - start && digest(&part) == expected
        };
        self.selection
            .map_or(self.document_digest == self.digest, |span| {
                matches_span(span, &self.digest)
            })
            && citation.is_none_or(|c| matches_span(c.span, &c.quote_digest))
    }
}

/// The author-reviewed subset of Writer Style findings.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub revision: u64,
    #[serde(default)]
    pub name: String,
    pub preserve: String,
    pub avoid: String,
    pub sources: Vec<Evidence>,
}

impl Profile {
    /// Bounded guidance safe to pass to an explicitly requested assistance
    /// workflow. It intentionally excludes source paths, evidence summaries,
    /// and any raw analysis material.
    pub fn guidance(&self) -> String {
        let mut guidance = format!("Writer Style (revision {})", self.revision);
        if !self.preserve.trim().is_empty() {
            guidance.push_str("\n\nPreserve:\n");
            guidance.push_str(self.preserve.trim());
        }
        if !self.avoid.trim().is_empty() {
            guidance.push_str("\n\nAvoid:\n");
            guidance.push_str(self.avoid.trim());
        }
        guidance
    }
}

/// Stable SHA-256 fingerprint for selected source text.
pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// Reads the approved profile, if the project has one.
pub fn load(root: &Path) -> Result<Option<Profile>> {
    let path = profile_path(root)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure!(
                metadata.file_type().is_file(),
                "Writer Style profile must be a regular file: {}",
                path.display()
            );
            ensure!(
                metadata.len() <= 2 * 1024 * 1024,
                "Writer Style profile exceeds 2 MiB"
            );
            let bytes = fs::read(&path)?;
            let profile = validate_bytes(&bytes)
                .with_context(|| format!("parsing Writer Style profile at {}", path.display()))?;
            Ok(Some(profile))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

pub(crate) fn validate_bytes(bytes: &[u8]) -> Result<Profile> {
    ensure!(
        bytes.len() <= 2 * 1024 * 1024,
        "Writer Style profile exceeds 2 MiB"
    );
    let profile: Profile = serde_json::from_slice(bytes)?;
    validate(&profile)?;
    Ok(profile)
}

/// Saves a new approved revision only if the caller's observed profile still
/// matches disk. The project lock makes the comparison and publication one
/// operation across cooperating editors.
pub fn save(root: &Path, expected: Option<&Profile>, mut draft: Profile) -> Result<Profile> {
    crate::with_book_lock(root, |root| {
        let current = load(root)?;
        ensure!(
            current.as_ref() == expected,
            "Writer Style profile changed. Please reload it before saving"
        );
        let revision = current.as_ref().map_or(1, |profile| profile.revision);
        ensure!(
            revision < u64::MAX,
            "Writer Style profile has no remaining revision numbers"
        );
        draft.revision = if current.is_some() {
            revision + 1
        } else {
            revision
        };
        validate(&draft)?;
        let bytes =
            serde_json::to_vec_pretty(&draft).context("serializing Writer Style profile")?;
        ensure!(
            bytes.len() <= 2 * 1024 * 1024,
            "Writer Style profile exceeds 2 MiB"
        );
        atomic_write(&profile_path(root)?, &bytes)?;
        Ok(draft)
    })
}

/// Clears the profile only if it is the exact revision the caller reviewed.
pub fn clear(root: &Path, expected: &Profile) -> Result<()> {
    crate::with_book_lock(root, |root| {
        let current = load(root)?;
        ensure!(
            current.as_ref() == Some(expected),
            "Writer Style profile changed. Please reload it before clearing"
        );
        let path = profile_path(root)?;
        fs::remove_file(&path).with_context(|| format!("clearing {}", path.display()))?;
        let parent = path
            .parent()
            .context("Writer Style profile path has no parent")?;
        sync_directory(parent)
    })
}

fn profile_path(root: &Path) -> Result<PathBuf> {
    let path = root.join(PROFILE);
    ensure_no_symlink_components(&path)?;
    Ok(path)
}

fn validate(profile: &Profile) -> Result<()> {
    ensure!(
        profile.name.len() <= MAX_LABEL,
        "Writer Style profile name is too long"
    );
    ensure!(
        profile.preserve.len() <= MAX_NOTES,
        "Writer Style Preserve notes are too long"
    );
    ensure!(
        profile.avoid.len() <= MAX_NOTES,
        "Writer Style Avoid notes are too long"
    );
    ensure!(
        profile.sources.len() <= MAX_SOURCES,
        "Too many Writer Style sources"
    );
    for source in &profile.sources {
        ensure!(
            !source.path.as_os_str().is_empty()
                && !source.path.is_absolute()
                && source.path.as_os_str().len() <= MAX_PATH
                && source
                    .path
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))),
            "Writer Style evidence path must be a bounded project-relative path"
        );
        ensure!(
            source.label.len() <= MAX_LABEL,
            "Writer Style evidence label is too long"
        );
        ensure!(
            source.summary.len() <= MAX_SUMMARY,
            "Writer Style evidence summary is too long"
        );
        ensure!(
            source.digest.len() == 64
                && source.digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                && (source.document_digest.is_empty()
                    || (source.document_digest.len() == 64
                        && source
                            .document_digest
                            .bytes()
                            .all(|byte| byte.is_ascii_hexdigit()))),
            "Writer Style evidence digest must be a SHA-256 hex fingerprint"
        );
        ensure!(
            source.analyzer.len() <= MAX_LABEL
                && source
                    .scene
                    .iter()
                    .chain(&source.artifact)
                    .all(|id| id.len() <= MAX_LABEL)
                && source.citations.len() <= 64,
            "Invalid Writer Style provenance"
        );
        for c in &source.citations {
            let [start, end] = c.span;
            ensure!(
                start < end
                    && source.selection.is_none_or(|[a, b]| a <= start && end <= b)
                    && [&c.provider, &c.model]
                        .iter()
                        .all(|x| !x.is_empty() && x.len() <= MAX_LABEL)
                    && [&c.note_digest, &c.quote_digest]
                        .iter()
                        .all(|x| x.len() == 64 && x.bytes().all(|b| b.is_ascii_hexdigit()))
                    && c.note(&profile.preserve, &profile.avoid).is_some(),
                "Invalid Writer Style citation"
            );
        }
        if let Some([start, end]) = source.selection {
            ensure!(
                start <= end,
                "Writer Style evidence selection has an invalid range"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Profile {
        Profile {
            preserve: "Keep the action interior and spare.".into(),
            avoid: "Avoid explanatory dialogue tags.".into(),
            sources: vec![Evidence {
                path: PathBuf::from("drafts/opening.md"),
                label: "Opening selection".into(),
                digest: digest("The door shut."),
                document_digest: digest("The door shut."),
                selection: Some([0, 13]),
                summary: "Short action beat.".into(),
                ..Default::default()
            }],
            ..Profile::default()
        }
    }

    #[test]
    fn save_compare_and_clear_preserve_an_ordinary_project() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("notes.md"), "# Notes\n")?;
        let first = save(root.path(), None, draft())?;
        assert_eq!(first.revision, 1);
        assert_eq!(load(root.path())?, Some(first.clone()));
        assert!(!root.path().join("novel.json").exists());
        assert_eq!(
            fs::read_to_string(root.path().join("notes.md"))?,
            "# Notes\n"
        );
        assert!(first.guidance().contains("revision 1"));
        assert!(!first.guidance().contains("Opening selection"));

        let conflict = save(root.path(), None, draft());
        assert!(conflict.is_err());
        let second = save(root.path(), Some(&first), draft())?;
        assert_eq!(second.revision, 2);
        assert!(clear(root.path(), &first).is_err());
        clear(root.path(), &second)?;
        assert_eq!(load(root.path())?, None);
        Ok(())
    }

    #[test]
    fn rejects_unbounded_or_unsafe_evidence() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut invalid = draft();
        invalid.sources[0].path = PathBuf::from("../outside.md");
        assert!(save(root.path(), None, invalid).is_err());

        let mut invalid = draft();
        invalid.sources[0].digest = "not-a-digest".into();
        assert!(save(root.path(), None, invalid).is_err());
        assert_eq!(load(root.path())?, None);
        Ok(())
    }
}
