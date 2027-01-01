//! Editorial exchange is separate from publication. Only the author keeps decisions.
use super::*;
use crate::book::atomic_write;
use sha2::{Digest, Sha256};

const INBOX: &str = ".qt/editorial-feedback.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorialComment {
    pub id: String,
    pub scene: String,
    pub quote: String,
    pub comment: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    schema: u32,
    story_id: String,
    revision_id: String,
    comments: Vec<EditorialComment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedbackStatus {
    Pending,
    Addressed,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    revision_id: String,
    original_line: usize,
    original_digest: String,
    item: EditorialComment,
    status: FeedbackStatus,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inbox {
    schema: u32,
    story_id: String,
    records: BTreeMap<String, Record>,
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn unique_line(text: &str, quote: &str) -> Result<usize> {
    ensure!(!quote.trim().is_empty(), "Enter an exact passage.");
    let index = text.find(quote).context("Passage not found")?;
    // Also detect overlapping matches, e.g. "aba" in "ababa".
    ensure!(
        text.rfind(quote) == Some(index),
        "Ambiguous passage. Include more surrounding text."
    );
    Ok(1 + text[..index].bytes().filter(|b| *b == b'\n').count())
}

impl ReaderScene {
    /// Check the exact reader quotation before adding it to the exchange.
    pub fn feedback_line(&self, quote: &str) -> Result<usize> {
        unique_line(&self.markdown, quote)
    }
}

impl EditorialComment {
    fn anchor(&self, package: &ReaderPackage) -> Result<(usize, String)> {
        validate_id(&self.id).context("Invalid feedback ID")?;
        ensure!(
            !self.comment.trim().is_empty(),
            "Enter feedback for {}.",
            self.id
        );
        let scene = package
            .scenes
            .iter()
            .find(|s| s.id == self.scene)
            .with_context(|| {
                format!("Scene {} is missing from the original edition.", self.scene)
            })?;
        let line = scene
            .feedback_line(&self.quote)
            .with_context(|| format!("Check the quote for {} in {}.", self.id, self.scene))?;
        Ok((line, digest(&scene.markdown)))
    }
}

/// Create a new portable file from the original published edition, never the working draft.
pub fn export_feedback(
    edition: &Path,
    comments: Vec<EditorialComment>,
    destination: &Path,
) -> Result<()> {
    write_feedback(load_reader_package(edition)?, comments, destination)
}

/// Export only against the exact published edition presented to the reader.
/// Use the same loaded bytes for revision checking and anchoring.
pub fn export_reviewed_feedback(
    edition: &Path,
    revision: &str,
    comments: Vec<EditorialComment>,
    destination: &Path,
) -> Result<()> {
    let package = load_reader_package(edition)?;
    ensure!(
        package.revision_id() == revision,
        "Reader edition changed. Reload it before exporting."
    );
    write_feedback(package, comments, destination)
}

fn write_feedback(
    package: ReaderPackage,
    comments: Vec<EditorialComment>,
    destination: &Path,
) -> Result<()> {
    ensure!(!comments.is_empty(), "No feedback to export.");
    let mut ids = BTreeSet::new();
    for item in &comments {
        item.anchor(&package)?;
        ensure!(ids.insert(&item.id), "Duplicate feedback ID {}.", item.id);
    }
    let data = Exchange {
        schema: 1,
        revision_id: package.revision_id(),
        story_id: package.story_id,
        comments,
    };
    write_new(destination, &serde_json::to_vec_pretty(&data)?)
}

impl Inbox {
    fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(INBOX);
        ensure_no_symlink_components(&path)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        ensure_regular_file(&path)?;
        let data: Self = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(data.schema == 1, "Unsupported editorial inbox version.");
        ensure!(
            data.records.iter().all(|(key, r)| key == &r.item.id),
            "Inconsistent feedback IDs."
        );
        Ok(Some(data))
    }

    fn save(&self, root: &Path) -> Result<()> {
        atomic_write(&root.join(INBOX), &serde_json::to_vec_pretty(self)?)
    }
}

/// Caller holds the book lock. Validate the whole batch before persisting any decisions.
pub fn import_feedback(root: &Path, story_id: &str, edition: &Path, file: &Path) -> Result<usize> {
    Book::load(root)?;
    ensure_no_symlink_components(file)?;
    ensure_regular_file(file)?;
    let data: Exchange =
        serde_json::from_slice(&fs::read(file)?).context("Invalid editorial feedback")?;
    ensure!(
        data.schema == 1 && !data.comments.is_empty(),
        "Expected version 1 feedback with comments."
    );
    let original = load_reader_package(edition)?;
    ensure!(
        data.story_id == story_id && original.story_id == story_id,
        "Feedback and original edition must match this story ID."
    );
    ensure!(
        data.revision_id == original.revision_id(),
        "Wrong revision. Select the unchanged original edition."
    );
    let mut inbox = Inbox::load(root)?.unwrap_or_else(|| Inbox {
        schema: 1,
        story_id: story_id.into(),
        records: BTreeMap::new(),
    });
    ensure!(
        inbox.story_id == story_id,
        "This inbox belongs to story {}.",
        inbox.story_id
    );
    let before = inbox.records.len();
    for item in data.comments {
        let (original_line, original_digest) = item.anchor(&original)?;
        if let Some(old) = inbox.records.get(&item.id) {
            ensure!(
                old.item == item && old.revision_id == data.revision_id,
                "Feedback ID {} conflicts with another comment. Nothing imported.",
                item.id
            );
            continue;
        }
        inbox.records.insert(
            item.id.clone(),
            Record {
                revision_id: data.revision_id.clone(),
                original_line,
                original_digest,
                item,
                status: FeedbackStatus::Pending,
            },
        );
    }
    let added = inbox.records.len() - before;
    if added != 0 {
        inbox.save(root)?;
    }
    Ok(added)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedbackReview {
    pub story_id: String,
    record: Record,
    current_digest: Option<String>,
    pub target: String,
    resolved_line: Option<usize>,
}

impl FeedbackReview {
    /// Line of the unique anchor in the saved scene at review time.
    pub fn resolved_source(&self) -> Option<(usize, String)> {
        Some((self.resolved_line?, self.current_digest.clone()?))
    }
    /// Stable source ID for navigation. Resolve it against the current book.
    pub fn scene_id(&self) -> &str {
        &self.record.item.scene
    }
    pub fn id(&self) -> &str {
        &self.record.item.id
    }
    pub fn status(&self) -> FeedbackStatus {
        self.record.status
    }
    pub fn report(&self) -> String {
        let r = &self.record;
        format!(
            "{} · {:?} · {}\nStory {} · revision {}\n\nOriginal passage · {} · line {}\n{}\n\nEditorial comment\n{}",
            r.item.id,
            r.status,
            self.target,
            self.story_id,
            r.revision_id,
            r.item.scene,
            r.original_line,
            r.item.quote,
            r.item.comment
        )
    }
}

fn current_scene(root: &Path, book: &Book, id: &str) -> Result<Option<String>> {
    let Some(scene) = book.scenes.iter().find(|s| s.id == id) else {
        return Ok(None);
    };
    let path = root.join(scene.path());
    ensure_no_symlink_components(&path)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure_regular_file(&path)?;
    Ok(Some(scene.read(root)?))
}

/// Recalculate conflicts against saved prose every time the author opens the inbox.
pub fn review_feedback(root: &Path) -> Result<Vec<FeedbackReview>> {
    let Some(inbox) = Inbox::load(root)? else {
        return Ok(vec![]);
    };
    let book = Book::load(root)?;
    let mut scenes = BTreeMap::new();
    let mut items = Vec::new();
    for record in inbox.records.into_values() {
        let id = &record.item.scene;
        if !scenes.contains_key(id) {
            scenes.insert(
                id.clone(),
                current_scene(root, &book, id)?.map(|text| (digest(&text), text)),
            );
        }
        let current = scenes[id].as_ref();
        let target = match current {
            None => "Missing scene or manuscript file".into(),
            Some((hash, _)) if *hash == record.original_digest => "Original scene unchanged".into(),
            Some((_, text)) => match unique_line(text, &record.item.quote) {
                Ok(line) => format!("Edited scene · unique match at line {line}"),
                Err(e) => format!("Conflict · {e}"),
            },
        };
        let resolved_line =
            current.and_then(|(_, text)| unique_line(text, &record.item.quote).ok());
        items.push(FeedbackReview {
            story_id: inbox.story_id.clone(),
            record,
            current_digest: current.map(|(hash, _)| hash.clone()),
            target,
            resolved_line,
        });
    }
    Ok(items)
}

/// Caller holds the book lock. A decision only changes the private record.
pub fn decide_feedback(root: &Path, shown: &FeedbackReview, status: FeedbackStatus) -> Result<()> {
    let mut inbox = Inbox::load(root)?.context("Feedback inbox missing")?;
    let record = inbox
        .records
        .get_mut(shown.id())
        .context("Feedback no longer exists")?;
    let current = current_scene(root, &Book::load(root)?, &record.item.scene)?;
    ensure!(
        shown.story_id == inbox.story_id
            && *record == shown.record
            && current.as_deref().map(digest) == shown.current_digest,
        "Feedback or manuscript changed. Reopen the inbox before deciding."
    );
    record.status = status;
    inbox.save(root)
}

#[cfg(test)]
mod tests {
    use super::unique_line;

    #[test]
    fn moved_unicode_anchor_resolves_but_duplicate_or_removed_anchor_does_not() {
        assert_eq!(
            unique_line("é\nintro\nThe signal", "The signal").unwrap(),
            3
        );
        assert!(unique_line("The signal\nThe signal", "The signal").is_err());
        assert!(unique_line("ababa", "aba").is_err());
        assert!(unique_line("The lantern", "The signal").is_err());
    }
}
