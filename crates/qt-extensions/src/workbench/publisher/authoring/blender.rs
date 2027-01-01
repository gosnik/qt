//! Read-only return path for sdk/publisher-blender.py. QT never opens the blend file.
use super::*;

#[derive(Deserialize)]
struct Return {
    schema: String,
    sheet_sha256: String,
    fps: u32,
    markers: Vec<Marker>,
    notes: Vec<Comment>,
}

#[derive(Deserialize)]
struct Marker {
    beat_id: String,
    frame: u64,
}

#[derive(Deserialize)]
struct Comment {
    frame: u32,
    author: String,
    text: String,
}

impl Binding {
    pub fn preview_blender(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        version: u64,
        relative: &str,
    ) -> Result<Vec<Note>> {
        drop(self.lease(m, root, true)?);
        let mut raw = Vec::new();
        std::fs::File::open(local_media::path(root, relative)?)?
            .take(262145)
            .read_to_end(&mut raw)?;
        ensure!(raw.len() <= 262144, "Feedback exceeds 256 KiB");
        let data: Return =
            serde_json::from_slice(&raw).context("Expected Blender feedback JSON")?;
        ensure!(
            data.schema == "qt.blender-feedback.v1"
                && (1..=240).contains(&data.fps)
                && (1..=100).contains(&data.notes.len()),
            "Expected 1–100 notes at 1–240 fps"
        );
        let book = self.reviewed_plan(m, root, p, version)?;
        ensure!(
            data.sheet_sha256 == digest(&book.production_sheet(p)?),
            "Feedback belongs to another production sheet"
        );
        let mut beats = book
            .script
            .beats
            .iter()
            .map(|beat| {
                Ok((
                    &beat.id,
                    beat.range(p.transcript()).context("Missing beat range")?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        beats.sort_by_key(|(_, cue)| cue.start);
        let fps = u64::from(data.fps);
        ensure!(
            beats.len() == data.markers.len()
                && beats.iter().zip(&data.markers).all(|((id, c), marker)| {
                    *id == &marker.beat_id && marker.frame == 1 + (c.start * fps).div_ceil(1000)
                }),
            "Cut markers changed. Review the new cut first."
        );
        let mut notes = Vec::new();
        for comment in data.notes {
            ensure!(
                comment.frame > 0
                    && !comment.text.trim().is_empty()
                    && !comment.author.trim().is_empty(),
                "Missing feedback time, author or text"
            );
            let at_ms = u64::from(comment.frame - 1) * 1000 / fps;
            let mut at = beats.iter().filter(|(_, c)| c.contains(&at_ms));
            let (id, _) = at.next().context("Note outside matched cut ranges")?;
            ensure!(at.next().is_none(), "Note overlaps multiple cut ranges");
            notes.push(Note {
                beat_id: (*id).clone(),
                at_ms,
                author: comment.author,
                text: comment.text,
            });
        }
        drop(self.lease(m, root, true)?);
        Ok(notes)
    }
}
