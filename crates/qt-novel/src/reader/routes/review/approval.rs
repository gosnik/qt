use super::*;

use crate::StoryEntry;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;

const NOTES_PATH: &str = "story/notes.json";

pub enum ReviewDecision {
    Replace,
    Fact {
        subject: String,
        attribute: String,
        claim: String,
    },
    Relationship {
        from: String,
        label: String,
        to: String,
    },
}

impl ReviewedFinding {
    /// The caller holds the book lock. Every approval still revalidates the
    /// route, exact evidence and local notebook revision before it writes.
    pub fn approve(&self, root: &Path, decision: ReviewDecision) -> Result<()> {
        let reader = self.review.check(root)?;
        let scene = reader
            .book
            .scenes
            .iter()
            .find(|s| s.id == self.finding.scene)
            .context("Missing reviewed scene")?;
        let prose = reader.prose.get(&scene.id).context("Missing scene prose")?;
        ensure!(
            self.review
                .route
                .rendered(&reader)?
                .get(self.finding.visit - 1)
                .copied()
                == Some(prose.as_str()),
            "This visit uses conditional prose. Edit the variant and approve both passages again."
        );
        let quote = self.finding.quote.as_str();
        // rfind also catches overlapping occurrences such as "aba" in "ababa".
        ensure!(
            prose.contains(quote) && prose.find(quote) == prose.rfind(quote),
            "Choose a unique passage. The quote is ambiguous in scene {}.",
            scene.id
        );
        let before = read_notes(root)?;
        ensure!(
            digest(before.as_deref()) == self.review.notes_digest,
            "The story notebook changed. Reopen the review before approving."
        );
        let before = before.unwrap_or_else(crate::starter_notes);
        match decision {
            ReviewDecision::Replace => {
                let replacement = self
                    .replacement()
                    .context("This finding has no suggested replacement")?;
                ensure!(
                    crate::Book::pending_restore(root)?.is_none(),
                    "Recover the interrupted restore in Versions first."
                );
                ensure!(
                    scene.read(root)? == *prose,
                    "The scene changed. Reopen the review."
                );
                // The caller holds the book lock. Preserve the complete
                // manuscript before changing a passage on disk.
                reader
                    .book
                    .create_snapshot_locked(root, "before-review-replacement")?;
                ensure!(
                    scene.read(root)? == *prose,
                    "The scene changed while creating the recovery version. Reopen the review."
                );
                crate::book::atomic_write(
                    &root.join(scene.path()),
                    prose.replacen(quote, replacement, 1).as_bytes(),
                )
            }
            ReviewDecision::Fact {
                subject,
                attribute,
                claim,
            } => self.propose(
                root,
                &before,
                StoryEntry::Fact {
                    subject,
                    attribute,
                    claim,
                    known_by: String::new(),
                    quote: quote.to_owned(),
                    state: "proposed".into(),
                },
            ),
            ReviewDecision::Relationship { from, label, to } => self.propose(
                root,
                &before,
                StoryEntry::Relationship {
                    from,
                    label,
                    to,
                    quote: quote.to_owned(),
                },
            ),
        }
    }

    fn propose(&self, root: &Path, before: &str, entry: StoryEntry) -> Result<()> {
        let key = match entry {
            StoryEntry::Relationship { .. } => "relationships",
            _ => "notes",
        };
        let after = entry.append(before, self.scene())?;
        // Compare normalized records after link resolution. Generated IDs
        // distinguish records on disk, but are not part of a proposal.
        let notebook: Value = serde_json::from_str(&after)?;
        let records = notebook[key]
            .as_array()
            .context("Expected notebook records")?;
        let (added, previous) = records.split_last().context("Missing new proposal")?;
        let normalized = |record: &Value| {
            let mut value = record.clone();
            if let Some(fields) = value.as_object_mut() {
                fields.remove("id");
            }
            value
        };
        let proposed = normalized(added);
        ensure!(
            !previous.iter().any(|r| normalized(r) == proposed),
            "This proposal already exists."
        );
        ensure!(
            notes_digest(root)? == self.review.notes_digest,
            "Notebook changed while proposing. Reopen the review."
        );
        crate::book::atomic_write(&root.join(NOTES_PATH), after.as_bytes())
    }
}

fn read_notes(root: &Path) -> Result<Option<String>> {
    let path = root.join(NOTES_PATH);
    crate::book::ensure_no_symlink_components(&path)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(
        fs::symlink_metadata(&path)?.is_file(),
        "Expected a regular story notebook"
    );
    Ok(Some(fs::read_to_string(path)?))
}

fn digest(data: Option<&str>) -> Option<[u8; 32]> {
    data.map(|text| Sha256::digest(text.as_bytes()).into())
}

// Local only. Never included in the evidence sent to a model.
pub(super) fn notes_digest(root: &Path) -> Result<Option<[u8; 32]>> {
    Ok(digest(read_notes(root)?.as_deref()))
}
