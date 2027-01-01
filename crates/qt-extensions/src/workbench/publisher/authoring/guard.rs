//! Guard synchronous delivery from a saved episode beat to a host editor.
use super::{Beat, Binding, Book, Context, Manager, Result, digest, ensure, local_media, read};
use std::{io::Read, path::Path};

impl Binding {
    /// Hold the live package and project leases until the consumer has received
    /// the saved beat. A nonempty excerpt must occur exactly once in its source.
    pub fn with_current_beat<T>(
        &self,
        m: &Manager,
        root: &Path,
        book: &Book,
        beat_id: &str,
        excerpt: &str,
        work: impl FnOnce(&Beat) -> Result<T>,
    ) -> Result<T> {
        ensure!(excerpt.len() <= 4096, "Source excerpt exceeds 4096 bytes");
        let _locks = self.lease(m, root, true)?;
        let current: Book = read(&self.file(m)?.with_extension("authoring.json"))?;
        ensure!(
            serde_json::to_vec(&current)? == serde_json::to_vec(book)?,
            "Episode changed. Reload the saved beat."
        );
        let mut beats = current.script.beats.iter().filter(|b| b.id == beat_id);
        let beat = beats.next().context("Saved beat unavailable")?;
        ensure!(beats.next().is_none(), "Ambiguous beat identity");
        if beat.source.is_empty() {
            ensure!(excerpt.is_empty(), "No saved source for this beat");
        } else {
            let mut bytes = Vec::new();
            local_media::open_source(root, &beat.source)?
                .take(2 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 2 * 1024 * 1024, "Source is too large");
            ensure!(
                current.sources.get(&beat.source) == Some(&digest(&bytes)),
                "Script source changed. Review the script again."
            );
            if !excerpt.is_empty() {
                let text = std::str::from_utf8(&bytes).context("Source must be UTF-8")?;
                super::evidence::unique_span(text, excerpt)?;
            }
        }
        work(beat)
    }
}
