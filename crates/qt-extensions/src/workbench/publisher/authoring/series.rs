//! Private project series notes. Editorial decisions have no release or upload authority.
pub mod clip;
pub mod derivative;
pub mod track;
use super::*;
use crate::workbench::publisher::Sources;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Callback,
    Topic,
    Footage,
    Preference,
    Short,
    Opening,
    Caption,
    Localization,
    AudienceFeedback,
}

/// Creator-selected evidence, kept private in the project library.
/// A source label is supplied by the creator and is never fetched or verified.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    pub source: String,
    pub excerpt: String,
}

impl Feedback {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.source.trim().is_empty()
                && self.source.len() <= 256
                && !self.source.chars().any(char::is_control)
                && !self.excerpt.trim().is_empty()
                && self.excerpt.len() <= 8192
                && !self.excerpt.contains('\0'),
            "Enter a source label and a private audience excerpt"
        );
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Draft {
    pub review: u64,
    pub beat_id: String,
    pub kind: Kind,
    pub text: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Draft,
    Approved,
    Closed,
}
pub enum Action {
    Approve,
    Close,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    // Omit for the original episode to preserve existing derivative digests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_slot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<Feedback>,
    pub id: String,
    pub draft: Draft,
    pub stage: Stage,
    pub title: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub sources: Sources,
    pub episode: String,
    pub video: String,
    pub transcript: String,
    pub script: String,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Library {
    pub version: u64,
    pub entries: Vec<Entry>,
}

impl Library {
    fn entry(&self, id: &str, version: u64) -> Result<&Entry> {
        ensure!(
            self.version == version,
            "Series changed. Refresh the library."
        );
        self.entries
            .iter()
            .find(|e| e.id == id)
            .context("Unknown series entry")
    }
}

impl Binding {
    pub fn series(&self, m: &Manager, root: &Path) -> Result<Library> {
        let _locks = self.lease(m, root, true)?;
        read(&self.project_file(m)?.with_extension("series.json"))
    }

    fn save_library(
        &self,
        m: &Manager,
        root: &Path,
        mut library: Library,
        review: Option<u64>,
    ) -> Result<Library> {
        let _locks = self.lease(m, root, false)?;
        let base = self.file(m)?;
        let file = self.project_file(m)?.with_extension("series.json");
        ensure!(
            read::<Library>(&file)?.version == library.version,
            "Series changed. Refresh the library."
        );
        if let Some(version) = review {
            ensure!(
                read::<Book>(&base.with_extension("authoring.json"))?.version == version,
                "Cut review changed. Reload first."
            );
        }
        library.version = library
            .version
            .checked_add(1)
            .context("Version exhausted")?;
        ensure!(
            serde_json::to_vec_pretty(&library)?.len() < 900_000,
            "Series library too large"
        );
        write(&file, &library)?;
        Ok(library)
    }

    pub fn save_idea(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        draft: &Draft,
        version: u64,
    ) -> Result<Library> {
        ensure!(
            draft.kind != Kind::AudienceFeedback,
            "Save audience feedback with its source and excerpt"
        );
        self.save_series_entry(m, root, p, draft, None, version)
    }

    pub fn save_feedback(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        draft: &Draft,
        feedback: &Feedback,
        version: u64,
    ) -> Result<Library> {
        ensure!(
            draft.kind == Kind::AudienceFeedback,
            "Choose audience feedback for this entry"
        );
        feedback.validate()?;
        self.save_series_entry(m, root, p, draft, Some(feedback), version)
    }

    fn save_series_entry(
        &self,
        m: &Manager,
        root: &Path,
        p: &Prepared,
        draft: &Draft,
        feedback: Option<&Feedback>,
        version: u64,
    ) -> Result<Library> {
        ensure!(
            !draft.text.trim().is_empty() && draft.text.len() <= 8192,
            "Enter a series note up to 8 KiB"
        );
        let mut library = self.series(m, root)?;
        ensure!(
            library.version == version,
            "Series changed. Refresh the library."
        );
        let book = self.reviewed_plan(m, root, p, draft.review)?;
        let beat = book
            .script
            .beats
            .iter()
            .find(|b| b.id == draft.beat_id)
            .context("Choose a reviewed beat")?;
        let range = beat.range(p.transcript()).context("Missing cut cue")?;
        let mut sources = p.sources().clone();
        sources.thumbnail.clear();
        library.entries.push(Entry {
            source_slot: self.1.clone(),
            feedback: feedback.cloned(),
            id: id(),
            draft: draft.clone(),
            stage: Stage::Draft,
            title: beat.title.clone(),
            start_ms: range.start,
            end_ms: range.end,
            sources,
            episode: p.episode().into(),
            video: p.video_hash().into(),
            transcript: p.transcript().revision().into(),
            script: book.script.revision()?,
        });
        self.save_library(m, root, library, Some(draft.review))
    }

    fn check_origin(&self, m: &Manager, root: &Path, e: &Entry) -> Result<Prepared> {
        match (&e.feedback, e.draft.kind) {
            (Some(feedback), Kind::AudienceFeedback) => feedback.validate()?,
            (None, Kind::AudienceFeedback) | (Some(_), _) => {
                anyhow::bail!("Invalid audience feedback evidence")
            }
            (None, _) => {}
        }
        let source = self.origin(m, root, e.source_slot.as_deref())?;
        let p = source.prepare(m, root, &e.sources)?;
        ensure!(
            p.episode() == e.episode
                && p.video_hash() == e.video
                && p.transcript().revision() == e.transcript,
            "Original video or transcript changed. Review the new cut separately."
        );
        let book = source.authoring(m, root)?;
        ensure!(
            book.history
                .iter()
                .any(|r| r.version == e.draft.review && r.script == e.script && r.matches(&p)),
            "Original review unavailable"
        );
        Ok(p)
    }

    pub fn decide_idea(
        &self,
        m: &Manager,
        root: &Path,
        id: &str,
        action: Action,
        version: u64,
    ) -> Result<Library> {
        let mut library = self.series(m, root)?;
        let e = library.entry(id, version)?;
        ensure!(e.stage != Stage::Closed, "Entry already closed");
        let stage = match action {
            Action::Approve => {
                ensure!(e.stage == Stage::Draft, "Entry already approved");
                self.check_origin(m, root, e)?;
                Stage::Approved
            }
            Action::Close => Stage::Closed,
        };
        library
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .context("Unknown series entry")?
            .stage = stage;
        self.save_library(m, root, library, None)
    }

    pub fn reuse_idea(&self, m: &Manager, root: &Path, id: &str, version: u64) -> Result<String> {
        let library = self.series(m, root)?;
        let e = library.entry(id, version)?;
        ensure!(
            e.stage == Stage::Approved,
            "Only approved entries can be reused"
        );
        self.check_origin(m, root, e)?;
        self.series(m, root)?.entry(id, version)?;
        Ok(format!(
            "{} [{} · {}–{} ms · review v{}]",
            e.draft.text.trim(),
            e.sources.video,
            e.start_ms,
            e.end_ms,
            e.draft.review
        ))
    }
}
