//! Revision-bound local footage attached to an individual planned shot.
use super::super::media;
use super::{Binding, Manager, Result, Script, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Footage {
    pub path: String,
    pub hash: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

fn check_range(range: Range<u64>, duration: u64) -> Result<()> {
    ensure!(
        range.start < range.end && range.end <= duration,
        "Choose a nonempty range within the video"
    );
    Ok(())
}

/// Recheck every attachment, probing each distinct project file only once.
pub(super) fn validate(script: &Script, root: &Path) -> Result<()> {
    let mut media_by_path = BTreeMap::new();
    let mut count = 0usize;
    for footage in script
        .beats
        .iter()
        .flat_map(|beat| &beat.shots)
        .filter_map(|shot| shot.footage.as_ref())
    {
        count += 1;
        ensure!(count <= 1000, "Too many footage attachments");
        ensure!(
            footage.path.len() <= 1024
                && footage.hash.len() == 64
                && footage
                    .hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "Invalid footage reference"
        );
        let path = media::path(root, &footage.path)?;
        let distinct = media_by_path.len();
        let info = match media_by_path.entry(path) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                ensure!(distinct < 16, "Too many distinct footage files");
                entry.insert(media::probe(root, &footage.path, None)?)
            }
        };
        ensure!(
            info.video_hash == footage.hash,
            "Footage changed. Review the shot again."
        );
        check_range(footage.start_ms..footage.end_ms, info.duration_ms)?;
    }
    Ok(())
}

impl Binding {
    /// Preview a frame from the selected range. The returned RGB24 frame is
    /// 480 by 270 pixels, as in the existing media review path.
    pub fn preview_footage(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        path: &str,
        range: Range<u64>,
    ) -> Result<(Footage, Vec<u8>)> {
        ensure!(path.len() <= 1024, "Footage path too long");
        ensure!(
            range.start < range.end,
            "Choose a nonempty range within the video"
        );
        {
            let _locks = self.lease(m, root, true)?;
            ensure!(
                self.authoring_version(m)? == version,
                "Reload the changed script"
            );
        }
        let info = media::probe(root, path, None)?;
        check_range(range.clone(), info.duration_ms)?;
        let frame = media::frame(root, path, &info.video_hash, Some(range.start))?;
        {
            let _locks = self.lease(m, root, true)?;
            ensure!(
                self.authoring_version(m)? == version,
                "Reload the changed script"
            );
        }
        Ok((
            Footage {
                path: path.into(),
                hash: info.video_hash,
                start_ms: range.start,
                end_ms: range.end,
            },
            frame,
        ))
    }

    // Caller holds the package lease.
    fn authoring_version(&self, m: &Manager) -> Result<u64> {
        let book: super::Book =
            crate::workbench::read(&self.file(m)?.with_extension("authoring.json"))?;
        Ok(book.version)
    }
}
