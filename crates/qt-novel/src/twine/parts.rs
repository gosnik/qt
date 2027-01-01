//! An explicitly ordered set of Twee fragments. The assembled text is an
//! editing buffer only. Never expand a directory or write back to a member.
use super::source::TwineSource;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

struct Assembly {
    text: String,
    offsets: Vec<usize>,
    revision: [u8; 32],
}

impl Assembly {
    fn read(paths: &[PathBuf]) -> Result<Self> {
        ensure!(
            (2..=128).contains(&paths.len()),
            "Choose 2 to 128 Twee files"
        );
        let mut text = String::new();
        let mut offsets = Vec::new();
        let mut seen = BTreeSet::new();
        let mut hash = Sha256::new();
        hash.update(b"qt.twee.parts.v1\0");
        for path in paths {
            ensure!(seen.insert(path), "Repeated Twee file: {}", path.display());
            ensure!(
                path.extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(
                        |ext| ext.eq_ignore_ascii_case("twee") || ext.eq_ignore_ascii_case("tw")
                    ),
                "Expected a .tw or .twee file: {}",
                path.display()
            );
            let raw = TwineSource::read_input(path)
                .with_context(|| format!("Reading {}", path.display()))?;
            // Bind boundaries and original bytes, including a BOM and final
            // line endings which can disappear in the assembled buffer.
            for bytes in [path.as_os_str().as_encoded_bytes(), raw.as_bytes()] {
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
            let member = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
            ensure!(
                member
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(|line| line.starts_with("::")),
                "{} must start with a Twee header",
                path.display()
            );
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            ensure!(
                text.len() + member.len() <= 16 * 1024 * 1024,
                "Combined Twee exceeds 16 MiB"
            );
            offsets.push(text.len());
            text.push_str(member);
        }
        Ok(Self {
            text,
            offsets,
            revision: hash.finalize().into(),
        })
    }
}

impl TwineSource {
    pub fn open_parts(paths: &[PathBuf]) -> Result<Self> {
        let Assembly {
            text,
            offsets,
            revision,
        } = Assembly::read(paths)?;
        let mut story = Self::validate(Self::twee(&text, &text, paths, &offsets)?)?;
        story.parts = paths.to_vec();
        story.disk_revision = revision;
        Ok(story)
    }

    pub fn parts(&self) -> &[PathBuf] {
        &self.parts
    }

    /// Newly created passages exist only in the draft until export.
    pub fn source_file(&self, name: &str) -> Option<&Path> {
        let passage = self.passages.iter().find(|p| p.name == name)?;
        self.parts.get(passage.part?).map(PathBuf::as_path)
    }

    pub(super) fn parts_match(&self) -> Result<bool> {
        Ok(Assembly::read(&self.parts)?.revision == self.disk_revision)
    }
}
