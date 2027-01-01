//! One independently reviewed local movie per approved series entry.
use super::*;
use crate::workbench::publisher::media;
use std::{fs, io::Write, path::PathBuf};

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Clip {
    entry: String,
    origin: String,
    output: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub version: u64,
    pub approved: bool,
}
impl Clip {
    pub(super) fn export_name(&self, kind: Kind) -> Result<String> {
        let prefix = if kind == Kind::Short {
            "short"
        } else {
            "opening"
        };
        Ok(format!(
            "{prefix}-{}.mp4",
            self.output.get(..16).context("Invalid render hash")?
        ))
    }
    pub fn entry(&self) -> &str {
        &self.entry
    }
    pub fn output_hash(&self) -> &str {
        &self.output
    }
}

pub struct Preview {
    clip: Clip,
    pub frames: Vec<u8>,
}

impl Binding {
    fn clip_file(&self, m: &Manager, id: &str) -> Result<PathBuf> {
        Ok(self
            .project_file(m)?
            .with_extension(format!("clip-{}.json", digest(id.as_bytes()))))
    }
    fn movie_file(&self, m: &Manager, c: &Clip) -> Result<PathBuf> {
        ensure!(
            c.output.len() == 64 && c.output.bytes().all(|b| b.is_ascii_hexdigit()),
            "Missing video render"
        );
        Ok(self
            .clip_file(m, &c.entry)?
            .with_extension(format!("{}.mp4", c.output)))
    }
    // The caller holds a package lease. Resolve project state again after slow media operations.
    pub(super) fn clip_state(&self, m: &Manager, id: &str) -> Result<(Entry, Clip)> {
        let library: Library = read(&self.project_file(m)?.with_extension("series.json"))?;
        let e = library.entry(id, library.version)?;
        ensure!(
            e.stage == Stage::Approved && matches!(e.draft.kind, Kind::Short | Kind::Opening),
            "Choose an approved short or opening"
        );
        let origin = digest(&serde_json::to_vec(e)?);
        let mut c: Clip = read(&self.clip_file(m, id)?)?;
        if c.version == 0 {
            c.entry = id.to_owned();
            c.origin = origin;
            c.start_ms = e.start_ms;
            c.end_ms = e.end_ms.min(e.start_ms + 60_000);
        } else {
            ensure!(c.entry == id && c.origin == origin, "Source entry changed");
        }
        Ok((e.clone(), c))
    }
    pub fn open_clip(&self, m: &Manager, root: &Path, id: &str) -> Result<Clip> {
        let _lease = self.lease(m, root, true)?;
        Ok(self.clip_state(m, id)?.1)
    }

    pub fn render_clip(&self, m: &Manager, root: &Path, draft: &Clip) -> Result<Clip> {
        let (e, current) = {
            let _lease = self.lease(m, root, true)?;
            self.clip_state(m, &draft.entry)?
        };
        ensure!(
            current.version == draft.version && draft.origin == current.origin,
            "Clip changed. Reopen it first."
        );
        let length = draft.end_ms.saturating_sub(draft.start_ms);
        ensure!(
            draft.start_ms >= e.start_ms
                && draft.end_ms <= e.end_ms
                && (1000..=60000).contains(&length),
            "Select 1–60 seconds within the source beat"
        );
        self.check_origin(m, root, &e)?;
        let file = self.clip_file(m, &draft.entry)?;
        let dir = tempfile::tempdir_in(file.parent().context("Missing clip folder")?)?;
        let output = dir.path().join("render.mp4");
        media::render_segment(
            &local_media::path(root, &e.sources.video)?,
            &output,
            draft.start_ms,
            length,
        )?;
        let probe = media::probe(dir.path(), "render.mp4", None)?;
        ensure!(
            probe.duration_ms.abs_diff(length) <= 100,
            "Rendered duration differs from the selection"
        );
        self.check_origin(m, root, &e)?;
        let next = Clip {
            version: current
                .version
                .checked_add(1)
                .context("Version exhausted")?,
            approved: false,
            output: probe.video_hash,
            ..draft.clone()
        };
        let _lease = self.lease(m, root, false)?;
        ensure!(
            self.clip_state(m, &draft.entry)?.1 == current,
            "Clip changed while rendering"
        );
        let destination = self.movie_file(m, &next)?;
        tempfile::TempPath::try_from_path(output)?.persist(&destination)?;
        write(&file, &next)?;
        if current.version > 0 && current.output != next.output {
            let _ = fs::remove_file(self.movie_file(m, &current)?);
        }
        Ok(next)
    }

    fn verified_movie(&self, m: &Manager, root: &Path, c: &Clip) -> Result<PathBuf> {
        let (e, current) = {
            let _lease = self.lease(m, root, true)?;
            self.clip_state(m, &c.entry)?
        };
        ensure!(
            current == *c && c.version > 0,
            "Render and review the current range first"
        );
        self.check_origin(m, root, &e)?;
        let file = self.movie_file(m, c)?;
        ensure!(
            fs::symlink_metadata(&file)?.is_file() && media::hash(&file)? == c.output,
            "Rendered file changed. Render again."
        );
        Ok(file)
    }

    pub fn play_clip(&self, m: &Manager, root: &Path, c: &Clip) -> Result<()> {
        let file = self.verified_movie(m, root, c)?;
        media::play_segment(&file)?;
        self.verified_movie(m, root, c)?;
        Ok(())
    }

    pub fn preview_clip(&self, m: &Manager, root: &Path, c: &Clip) -> Result<Preview> {
        let path = self.verified_movie(m, root, c)?;
        let frames = media::sample_segment(&path)?;
        ensure!(
            media::hash(&path)? == c.output && self.open_clip(m, root, &c.entry)? == *c,
            "Clip changed during preview"
        );
        Ok(Preview {
            clip: c.clone(),
            frames,
        })
    }

    pub fn approve_clip(&self, m: &Manager, root: &Path, preview: &Preview) -> Result<Clip> {
        let c = &preview.clip;
        self.verified_movie(m, root, c)?;
        let _lease = self.lease(m, root, false)?;
        ensure!(
            !c.approved && self.clip_state(m, &c.entry)?.1 == *c,
            "Review the latest render"
        );
        let approved = Clip {
            approved: true,
            version: c.version.checked_add(1).context("Version exhausted")?,
            ..c.clone()
        };
        write(&self.clip_file(m, &c.entry)?, &approved)?;
        Ok(approved)
    }

    pub fn export_clip(&self, m: &Manager, root: &Path, c: &Clip) -> Result<String> {
        ensure!(c.approved, "Approve this render first");
        let root = root.canonicalize()?;
        let path = self.verified_movie(m, &root, c)?;
        let mut stage = tempfile::NamedTempFile::new_in(&root)?;
        let mut input = fs::File::open(path)?.take(67108865);
        std::io::copy(&mut input, &mut stage)?;
        stage.flush()?;
        stage.as_file().sync_all()?;
        ensure!(
            media::hash(stage.path())? == c.output,
            "Rendered file changed while copying"
        );
        self.verified_movie(m, &root, c)?;
        let _lease = self.lease(m, &root, true)?;
        let (entry, current) = self.clip_state(m, &c.entry)?;
        ensure!(current == *c, "Clip changed during export");
        let name = c.export_name(entry.draft.kind)?;
        stage
            .persist_noclobber(root.join(&name))
            .map_err(|e| e.error)
            .with_context(|| format!("Could not create {name} without overwriting a file"))?;
        Ok(name)
    }
}
