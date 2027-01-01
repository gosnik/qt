//! Local caption derivatives have their own revision and approval. They cannot authorize uploads.
use super::*;
use crate::workbench::publisher::{Format, Transcript, release::language};
use std::{io::Write, path::PathBuf};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Track {
    entry: String,
    origin: String,
    pub version: u64,
    pub language: String,
    pub text: String,
    pub approved: Option<String>,
}

fn time(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn subrip(transcript: &Transcript) -> String {
    let mut output = String::new();
    for (i, c) in transcript.cues().iter().enumerate() {
        output.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            time(c.start_ms),
            time(c.end_ms),
            c.text
        ));
    }
    output
}

impl Track {
    pub(super) fn export_name(&self) -> Result<String> {
        Ok(format!(
            "captions-{}-{}.srt",
            self.language,
            &self.revision()?[..16]
        ))
    }
    pub fn entry(&self) -> &str {
        &self.entry
    }
    pub fn revision(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "qt.track.v1",
            &self.entry,
            &self.origin,
            &self.language,
            &self.text,
        ))?))
    }
    fn check(&self, p: &Prepared) -> Result<()> {
        ensure!(
            language(&self.language),
            "Enter a language code such as en or fr-CA"
        );
        let output = Transcript::parse(self.text.as_bytes(), Format::Srt, p.duration_ms())?;
        let original = p.transcript().cues();
        ensure!(
            output
                .cues()
                .iter()
                .map(|c| (c.start_ms, c.end_ms))
                .eq(original.iter().map(|c| (c.start_ms, c.end_ms))),
            "Keep all original cue numbers and times"
        );
        ensure!(
            output.cues() != original,
            "Edit the caption text before saving a derivative"
        );
        Ok(())
    }
}

impl Library {
    fn track_origin(&self, id: &str) -> Result<String> {
        let e = self.entry(id, self.version)?;
        ensure!(
            e.stage == Stage::Approved
                && matches!(e.draft.kind, Kind::Caption | Kind::Localization),
            "Choose an approved caption or localization entry"
        );
        Ok(digest(&serde_json::to_vec(e)?))
    }
}

impl Binding {
    fn track_file(&self, m: &Manager, id: &str) -> Result<PathBuf> {
        Ok(self
            .project_file(m)?
            .with_extension(format!("track-{}.json", digest(id.as_bytes()))))
    }

    // Called with the project and package lease held. A close or edit during
    // media inspection must win over a pending save or export.
    pub(super) fn stored_track(&self, m: &Manager, id: &str, origin: &str) -> Result<Track> {
        let library: Library = read(&self.project_file(m)?.with_extension("series.json"))?;
        ensure!(
            library.track_origin(id)? == origin,
            "Source entry changed. Reopen the track."
        );
        let track: Track = read(&self.track_file(m, id)?)?;
        ensure!(
            track.version == 0 || (track.entry == id && track.origin == origin),
            "Track belongs to another source"
        );
        Ok(track)
    }

    pub fn open_track(&self, m: &Manager, root: &Path, id: &str) -> Result<Track> {
        let library = self.series(m, root)?;
        let origin = library.track_origin(id)?;
        let p = self.check_origin(m, root, library.entry(id, library.version)?)?;
        let _locks = self.lease(m, root, true)?;
        let mut track = self.stored_track(m, id, &origin)?;
        if track.version == 0 {
            track.entry = id.to_owned();
            track.origin = origin;
            track.text = subrip(p.transcript());
        }
        Ok(track)
    }

    fn validate_track(&self, m: &Manager, root: &Path, track: &Track) -> Result<()> {
        let library = self.series(m, root)?;
        ensure!(
            library.track_origin(&track.entry)? == track.origin,
            "Track source changed"
        );
        let p = self.check_origin(m, root, library.entry(&track.entry, library.version)?)?;
        track.check(&p)
    }

    pub fn save_track(
        &self,
        m: &Manager,
        root: &Path,
        track: &Track,
        approve: bool,
    ) -> Result<Track> {
        self.validate_track(m, root, track)?;
        let _locks = self.lease(m, root, false)?;
        let stored = self.stored_track(m, &track.entry, &track.origin)?;
        ensure!(
            stored.version == track.version,
            "Track changed. Reopen the current version."
        );
        let mut next = track.clone();
        next.approved = if approve {
            ensure!(
                stored.version > 0 && stored.revision()? == track.revision()?,
                "Save the exact draft before approval"
            );
            Some(stored.revision()?)
        } else {
            None
        };
        next.version = stored.version.checked_add(1).context("Version exhausted")?;
        ensure!(
            serde_json::to_vec_pretty(&next)?.len() < 900000,
            "Track exceeds local review storage"
        );
        write(&self.track_file(m, &track.entry)?, &next)?;
        Ok(next)
    }

    fn checked_approval(&self, m: &Manager, track: &Track, revision: &str) -> Result<()> {
        let stored = self.stored_track(m, &track.entry, &track.origin)?;
        ensure!(
            stored.version == track.version
                && stored.approved.as_deref() == Some(revision)
                && stored.revision()? == revision,
            "Track approval expired. Reopen the current version."
        );
        Ok(())
    }

    pub fn export_track(&self, m: &Manager, root: &Path, track: &Track) -> Result<String> {
        let root = root.canonicalize()?;
        let revision = track.revision()?;
        ensure!(
            track.approved.as_ref() == Some(&revision),
            "Approve the exact track before export"
        );
        // Check stored approval before staging project bytes. Recheck after
        // probing the source in case the entry was closed or edited meanwhile.
        {
            let _locks = self.lease(m, &root, true)?;
            self.checked_approval(m, track, &revision)?;
        }
        let mut stage = tempfile::NamedTempFile::new_in(&root)?;
        stage.write_all(track.text.as_bytes())?;
        stage.as_file().sync_all()?;
        self.validate_track(m, &root, track)?;
        let name = track.export_name()?;
        let _locks = self.lease(m, &root, true)?;
        self.checked_approval(m, track, &revision)?;
        stage
            .persist_noclobber(root.join(&name))
            .map_err(|e| e.error)
            .with_context(|| format!("Cannot create {name} without overwriting a file"))?;
        Ok(name)
    }
}
