//! Each saved card has an independent private portrait. Only the working copy
//! survives a restart. A preview is always rebuilt from the current JPEG.
use super::{Binding, Manager, Record, digest, input, read, write};
use crate::workbench::archive;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub card: usize,
    pub version: u64,
    pub x: u16,
    pub y: u16,
    pub caption: String,
    pub description: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preview {
    pub jpeg: Vec<u8>,
    /// Scoped to the open editor. Never written to the private draft.
    pub revision: String,
    content: String,
}

impl Draft {
    fn validate(&self, complete: bool) -> Result<()> {
        ensure!(
            self.card < 3 && self.version > 0 && self.x <= 1000 && self.y <= 1000,
            "Invalid Story card or framing"
        );
        for text in [&self.caption, &self.description] {
            ensure!(
                (!complete || !text.trim().is_empty())
                    && text.len() <= 16 * 1024
                    && !text.contains('\0'),
                "Use up to 16 KiB each for the caption and description. Both are required for preview."
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    scope: String,
    path: String,
    hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    revision: u64,
    origin: Origin,
    draft: Draft,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub draft: Draft,
    initial: Draft,
    origin: Origin,
    baseline: Option<Saved>,
    needs_choice: bool,
    review_scope: [u8; 16],
}

impl Session {
    pub fn needs_decision(&self) -> bool {
        self.needs_choice
    }
    pub fn saved(&self) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|b| b.draft == self.draft && b.origin == self.origin)
    }
    pub fn previous_source(&self) -> Option<&str> {
        self.baseline.as_ref().map(|b| b.origin.path.as_str())
    }
    pub fn resume(&mut self, keep: bool) {
        if !self.needs_choice {
            return;
        }
        if !keep {
            self.draft = self.initial.clone();
        }
        self.needs_choice = false;
    }
}

impl Binding {
    fn story_path(&self, m: &Manager, card: usize) -> Result<PathBuf> {
        Ok(self.file(m)?.with_extension(format!("story-{card}.json")))
    }

    fn story_scope(&self, card: usize) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "instagram.story-draft.v1",
            &self.0.selection,
            self.campaign_key(),
            card,
        ))?))
    }

    // The caller holds a project lease. A corrupt record must never become
    // an empty slot that a subsequent save could silently replace.
    fn read_story(&self, m: &Manager, card: usize) -> Result<Option<Saved>> {
        let path = self.story_path(m, card)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let saved = read::<Option<Saved>>(&path)?.context("Unreadable Story draft")?;
        saved.draft.validate(false)?;
        ensure!(
            saved.revision > 0
                && saved.origin.scope == self.story_scope(card)?
                && saved.draft.card == card,
            "Story draft belongs to another card or campaign"
        );
        Ok(Some(saved))
    }

    pub fn open_story(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        card: usize,
    ) -> Result<Session> {
        let (photo, baseline) = {
            let _lease = self.lease(m, root, true)?;
            let current: Record = read(&self.file(m)?)?;
            ensure!(
                version > 0 && current.version == version,
                "Carousel changed. Reload first."
            );
            let photo = current
                .draft
                .cards
                .get(card)
                .context("Choose a carousel photo")?
                .clone();
            (photo, self.read_story(m, card)?)
        };
        let origin = Origin {
            scope: self.story_scope(card)?,
            path: photo.source.clone(),
            hash: digest(&input(root, &photo)?),
        };
        let initial = Draft {
            version,
            card,
            x: 500,
            y: 500,
            caption: String::new(),
            description: photo.alt,
        };
        let mut draft = initial.clone();
        let mut needs_choice = false;
        if let Some(saved) = &baseline {
            needs_choice = saved.origin != origin || saved.draft.version != version;
            draft = saved.draft.clone();
            draft.version = version;
        }
        let session = Session {
            draft,
            initial,
            origin,
            baseline,
            needs_choice,
            review_scope: rand::random(),
        };
        let _lease = self.lease(m, root, true)?;
        self.check_story(m, &session)?;
        Ok(session)
    }

    fn check_story(&self, m: &Manager, s: &Session) -> Result<super::Card> {
        let current: Record = read(&self.file(m)?)?;
        let d = &s.draft;
        ensure!(
            current.version == d.version
                && d.version == s.initial.version
                && d.card == s.initial.card
                && self.story_scope(d.card)? == s.origin.scope,
            "Campaign changed. Reopen the Story."
        );
        let card = current
            .draft
            .cards
            .get(d.card)
            .context("Choose a carousel photo")?;
        ensure!(
            card.source == s.origin.path && self.read_story(m, d.card)? == s.baseline,
            "Story changed in another window. Reopen it before continuing."
        );
        Ok(card.clone())
    }

    fn story_source(
        &self,
        m: &Manager,
        root: &Path,
        s: &Session,
        complete: bool,
    ) -> Result<Vec<u8>> {
        ensure!(
            !s.needs_decision(),
            "Choose how to use the saved draft first."
        );
        s.draft.validate(complete)?;
        let card = {
            let _lease = self.lease(m, root, true)?;
            self.check_story(m, s)?
        };
        let source = input(root, &card)?;
        ensure!(
            digest(&source) == s.origin.hash,
            "Photo changed. Reopen the Story. Review again."
        );
        Ok(source)
    }

    pub fn save_story(&self, m: &Manager, root: &Path, s: &Session) -> Result<Session> {
        self.story_source(m, root, s, false)?;
        let _lease = self.lease(m, root, false)?;
        self.check_story(m, s)?;
        let revision = s
            .baseline
            .as_ref()
            .map_or(0, |b| b.revision)
            .checked_add(1)
            .context("Story version exhausted")?;
        let saved = Saved {
            revision,
            draft: s.draft.clone(),
            origin: s.origin.clone(),
        };
        write(&self.story_path(m, s.draft.card)?, &saved)?;
        Ok(Session {
            baseline: Some(saved),
            review_scope: rand::random(),
            ..s.clone()
        })
    }

    pub fn preview_story(&self, m: &Manager, root: &Path, session: &Session) -> Result<Preview> {
        let source = self.story_source(m, root, session, true)?;
        let draft = &session.draft;
        let photo = super::encode_crop(
            &source,
            super::decode_photo(&source)?,
            draft.x,
            draft.y,
            (9, 16),
        )?;
        let jpeg = photo.jpeg;
        let content = digest(&serde_json::to_vec(&(
            "instagram.story.v1",
            &self.0.selection,
            self.campaign_key(),
            draft,
            &session.origin.path,
            photo.source_hash,
            digest(&jpeg),
        ))?);
        let _lease = self.lease(m, root, true)?;
        self.check_story(m, session)?;
        // Scope the decision separately so an old preview cannot authorize a
        // later session, but re-reviewing identical output cannot duplicate it.
        let revision = digest(&serde_json::to_vec(&(session.review_scope, &content))?);
        Ok(Preview {
            jpeg,
            revision,
            content,
        })
    }

    pub fn export_story(
        &self,
        m: &Manager,
        root: &Path,
        session: &Session,
        reviewed: &str,
    ) -> Result<PathBuf> {
        let canonical = root.canonicalize()?;
        let root = canonical.as_path();
        let preview = self.preview_story(m, root, session)?;
        ensure!(
            preview.revision == reviewed,
            "Photo or story text changed. Review again."
        );
        let _locks = self.lease(m, root, false)?;
        self.check_story(m, session)?;
        let draft = &session.draft;
        let out = root.join(format!("story-{}", preview.content));
        let stage = tempfile::tempdir_in(root)?;
        for (name, bytes) in [
            ("story.jpg", preview.jpeg.as_slice()),
            ("caption.txt", draft.caption.as_bytes()),
            ("description.txt", draft.description.as_bytes()),
        ] {
            let mut file = fs::File::create_new(stage.path().join(name))?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        #[cfg(not(windows))]
        archive::sync_directory(stage.path())?;
        archive::publish_no_replace(stage.path(), &out)
            .context("Cannot replace an existing story export")?;
        let _ = stage.keep();
        #[cfg(not(windows))]
        archive::sync_directory(root)?;
        Ok(out)
    }
}
