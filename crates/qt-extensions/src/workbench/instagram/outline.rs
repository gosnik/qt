//! Explicit local handoff from a reviewed Publisher cut to a carousel draft.
use super::{Binding, Manager, Record};
use crate::workbench::publisher;
use anyhow::{Context, Result, ensure};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub title: String,
    pub revision: String,
    pub cues: Vec<(u64, String)>,
    ends: Vec<u64>,
    project: std::path::PathBuf,
    generation: u64,
    campaign: String,
    pub(super) destination_version: u64,
    episode: String,
    pub(super) episode_version: u64,
}

impl Outline {
    pub fn cue_end(&self, index: usize) -> Option<u64> {
        self.ends.get(index).copied()
    }
}

impl Binding {
    /// Inspect a saved, locally reviewed cut. This never changes either workbench.
    pub fn outline(
        &self,
        m: &Manager,
        root: &Path,
        episode: &publisher::Binding,
    ) -> Result<Outline> {
        let destination = self.load(m, root)?;
        let source = episode.load(m, root)?;
        let reviewed = source
            .reviewed()
            .context("Review the Publisher release first")?;
        let prepared = episode.prepare(
            m,
            root,
            source
                .sources()
                .context("Prepare the Publisher cut first")?,
        )?;
        ensure!(
            prepared.matches(&source) && prepared.revision(&source.metadata)? == reviewed,
            "Publisher review changed. Review it again."
        );
        let cues = prepared
            .transcript()
            .cues()
            .iter()
            .map(|cue| {
                (
                    cue.start_ms,
                    cue.text.split_whitespace().collect::<Vec<_>>().join(" "),
                )
            })
            .collect::<Vec<_>>();
        ensure!(
            cues.len() >= 3,
            "Choose a transcript with at least three cues"
        );
        let result = Outline {
            title: source.metadata.copy.title.clone(),
            revision: reviewed.into(),
            cues,
            ends: prepared
                .transcript()
                .cues()
                .iter()
                .map(|cue| cue.end_ms)
                .collect(),
            project: self.0.selection.clone(),
            generation: self.0.generation,
            campaign: self.campaign_key().into(),
            destination_version: destination.version,
            episode: episode.queue_id().into(),
            episode_version: source.version(),
        };
        let current = episode.load(m, root)?;
        ensure!(
            current.version() == source.version() && current.reviewed() == Some(reviewed),
            "Publisher release changed. Preview again."
        );
        ensure!(
            self.load(m, root)?.version == destination.version,
            "Carousel changed. Preview again."
        );
        Ok(result)
    }

    /// Return a draft only: saving, review and publication remain separate.
    pub fn apply_outline(
        &self,
        m: &Manager,
        root: &Path,
        working: Record,
        episode: &publisher::Binding,
        outline: &Outline,
        indices: [usize; 3],
    ) -> Result<super::Draft> {
        ensure!(
            indices[0] < indices[1] && indices[1] < indices[2] && indices[2] < outline.cues.len(),
            "Choose three distinct cues in order"
        );
        ensure!(
            working.version == outline.destination_version
                && self.campaign_key() == outline.campaign
                && episode.queue_id() == outline.episode,
            "Carousel or episode changed. Preview again."
        );
        ensure!(
            self.outline(m, root, episode)? == *outline,
            "Outline changed. Preview again."
        );
        let mut draft = working.draft;
        for (card, index) in draft.cards.iter_mut().zip(indices) {
            let text = &outline.cues[index].1;
            ensure!(
                text.len() <= 16 * 1024 && !text.contains('\0'),
                "Selected cue exceeds the card purpose limit"
            );
            if card.purpose.trim().is_empty() {
                card.purpose.clone_from(text);
            }
        }
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::{digest, pack};
    use qt_core::AgentHome;
    use std::{collections::BTreeSet, fs};

    #[test]
    fn reviewed_cues_are_scoped_private_and_rechecked() -> Result<()> {
        let Some(fixture) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
            return Ok(());
        };
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        for name in ["title-cards.mp4", "title-cards.srt", "thumbnail.png"] {
            fs::copy(Path::new(&fixture).join(name), root.join(name))?;
        }
        let manager = Manager::new(&AgentHome::new(temp.path().join("home")));
        let other = Manager::new(&AgentHome::new(temp.path().join("home")));
        let install = |name: &str| -> Result<String> {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/workbenches")
                .join(name);
            let bytes = pack::pack(&path)?;
            let pin = manager.install_pinned(&bytes, &digest(&bytes))?;
            manager.enable(&pin, true)?;
            Ok(pin)
        };
        let youtube = install("publisher")?;
        let instagram = install("instagram")?;
        manager.activate(&root, &youtube, BTreeSet::from(["publisher.ui".into()]))?;
        let wb = manager.activate(&root, &instagram, BTreeSet::from(["instagram.ui".into()]))?;
        let ig = wb.instagram_binding().context("Missing Instagram")?;
        let pub_binding = wb.publisher_binding().context("Missing Publisher")?;
        let sources = publisher::Sources {
            video: "title-cards.mp4".into(),
            transcript: "title-cards.srt".into(),
            thumbnail: "thumbnail.png".into(),
        };
        let prepared = pub_binding.prepare(&manager, &root, &sources)?;
        assert!(ig.outline(&manager, &root, pub_binding).is_err());
        let mut record = pub_binding.load(&manager, &root)?;
        record.metadata = publisher::Metadata {
            copy: prepared.suggest(),
            channel: "channel_1".into(),
            language: "en".into(),
            caption_language: "en".into(),
            captions: true,
            made_for_kids: Some(false),
            altered: Some(false),
            credits: String::new(),
        };
        let approval = prepared.revision(&record.metadata)?;
        pub_binding.save(&manager, &root, &prepared, record, Some(&approval))?;
        let snapshot = ig.outline(&manager, &root, pub_binding)?;
        assert_eq!(snapshot.revision, approval);
        assert_eq!(snapshot.cues.len(), 3);
        assert_eq!(
            snapshot.cues.iter().map(|c| c.0).collect::<Vec<_>>(),
            [0, 12_000, 24_000]
        );
        assert_eq!(snapshot.cues[2].1, "Colour Repeat a single accent.");
        let mut draft = ig.load(&manager, &root)?;
        draft.draft.account = "studio".into();
        draft.draft.cards[1].purpose = "author purpose".into();
        draft.draft.cards[1].source = "private.jpg".into();
        let result = ig.apply_outline(
            &manager,
            &root,
            draft.clone(),
            pub_binding,
            &snapshot,
            [0, 1, 2],
        )?;
        assert_eq!(result.cards[0].purpose, snapshot.cues[0].1);
        assert_eq!(result.cards[1].purpose, "author purpose");
        assert_eq!(result.cards[1].source, "private.jpg");
        assert!(ig.load(&manager, &root)?.draft.cards[0].purpose.is_empty());
        for indices in [[0, 0, 2], [1, 0, 2], [0, 1, 3]] {
            assert!(
                ig.apply_outline(
                    &manager,
                    &root,
                    draft.clone(),
                    pub_binding,
                    &snapshot,
                    indices
                )
                .is_err()
            );
        }
        let mut forged = snapshot.clone();
        forged.cues[0].1 = "fabricated".into();
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                draft.clone(),
                pub_binding,
                &forged,
                [0, 1, 2]
            )
            .is_err()
        );
        let video = root.join("title-cards.mp4");
        let original_video = fs::read(&video)?;
        let mut changed_video = original_video.clone();
        changed_video.push(0);
        fs::write(&video, changed_video)?;
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                draft.clone(),
                pub_binding,
                &snapshot,
                [0, 1, 2]
            )
            .is_err()
        );
        fs::write(&video, original_video)?;
        let other_campaign = ig.add_campaign(&manager, &root, "Other")?.binding;
        assert!(
            other_campaign
                .apply_outline(
                    &manager,
                    &root,
                    draft.clone(),
                    pub_binding,
                    &snapshot,
                    [0, 1, 2]
                )
                .is_err()
        );
        let other_episode = pub_binding.add_episode(&manager, &root, "Other")?.binding;
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                draft.clone(),
                &other_episode,
                &snapshot,
                [0, 1, 2]
            )
            .is_err()
        );
        let transcript = root.join("title-cards.srt");
        let original = fs::read(&transcript)?;
        fs::write(&transcript, [original.as_slice(), b"\n"].concat())?;
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                draft.clone(),
                pub_binding,
                &snapshot,
                [0, 1, 2]
            )
            .is_err()
        );
        fs::write(&transcript, original)?;
        ig.save(&manager, &root, &draft.draft, draft.version, None)?;
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                draft.clone(),
                pub_binding,
                &snapshot,
                [0, 1, 2]
            )
            .is_err()
        );
        let fresh = ig.outline(&manager, &root, pub_binding)?;
        let current = ig.load(&manager, &root)?;
        assert!(
            ig.create_reel(&manager, &root, pub_binding, &fresh, [0, 0, 2])
                .is_err()
        );
        let mut forged_reel = fresh.clone();
        forged_reel.cues[2].1 = "unreviewed".into();
        assert!(
            ig.create_reel(&manager, &root, pub_binding, &forged_reel, [0, 1, 2])
                .is_err()
        );
        assert!(ig.reel(&manager, &root)?.is_none());
        assert!(
            other_campaign
                .create_reel(&manager, &root, pub_binding, &fresh, [0, 1, 2])
                .is_err()
        );
        let mut reel = ig.create_reel(&manager, &root, pub_binding, &fresh, [0, 1, 2])?;
        assert_eq!(
            reel.cues()
                .iter()
                .map(|cue| cue.start_ms)
                .collect::<Vec<_>>(),
            [0, 12_000, 24_000]
        );
        assert!(
            ig.create_reel(&manager, &root, pub_binding, &fresh, [0, 1, 2])
                .is_err()
        );
        assert_eq!(reel.cues()[2].end_ms, 36_000);
        assert!(reel.handoff().is_err());
        for direction in &mut reel.directions {
            direction.visual = "Hold on title".into();
            direction.accessibility = "Read title aloud".into();
        }
        reel.directions[0].visual = "Wide harbour opening".into();
        reel.directions[0].accessibility = "Describe harbour opening".into();
        reel.caption = "Field Notes at the harbour".into();
        let saved_reel = ig.save_reel(&manager, &root, reel.clone())?;
        assert_eq!(ig.reel(&other, &root)?.unwrap(), saved_reel);
        let export = ig.export_reel(&manager, &root, &saved_reel)?;
        assert!(ig.save_reel(&other, &root, reel).is_err());
        assert!(
            other_campaign
                .save_reel(&other, &root, saved_reel.clone())
                .is_err()
        );
        assert!(ig.export_reel(&manager, &root, &saved_reel).is_err());
        let bytes = fs::read(&export)?;
        assert_eq!(bytes, saved_reel.handoff()?.as_bytes());
        assert!(
            bytes
                .windows(b"Wide harbour opening".len())
                .any(|w| w == b"Wide harbour opening")
        );
        assert!(!String::from_utf8_lossy(&bytes).contains("studio"));
        let mut stale = saved_reel.clone();
        stale.caption = "Changed after review".into();
        assert!(ig.export_reel(&manager, &root, &stale).is_err());
        let new = ig.save_reel(&other, &root, stale)?;
        assert!(ig.export_reel(&manager, &root, &saved_reel).is_err());
        other.enable(&youtube, false)?;
        assert_eq!(ig.reel(&manager, &root)?.as_ref(), Some(&new));
        assert!(
            ig.apply_outline(
                &manager,
                &root,
                current.clone(),
                pub_binding,
                &fresh,
                [0, 1, 2]
            )
            .is_err()
        );
        other.enable(&youtube, true)?;
        other.enable(&instagram, false)?;
        assert!(ig.reel(&manager, &root).is_err());
        assert!(ig.export_reel(&manager, &root, &new).is_err());
        assert!(
            ig.apply_outline(&manager, &root, current, pub_binding, &fresh, [0, 1, 2])
                .is_err()
        );
        Ok(())
    }
}
