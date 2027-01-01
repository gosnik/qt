//! Read-only comparison of a saved linear scene against an author-selected
//! version. Only the explicit staging operation writes the private ledger.
use super::*;
use crate::Snapshot;
use similar::{DiffTag, TextDiff};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Baseline {
    pub version: Snapshot,
    pub revision: String,
}

impl Baseline {
    pub fn check(&self, root: &Path, scene: &str) -> Result<()> {
        ensure!(
            Book::snapshot_scene(root, &self.version, scene)?.0 == self.revision,
            "Compared version changed. Compare the passages again."
        );
        Ok(())
    }
}

pub struct Passage {
    pub before: String,
    pub after: String,
    pub span: [usize; 2],
}

pub struct Comparison {
    root: PathBuf,
    base: Baseline,
    scene: Scene,
    revision: String,
    passages: Vec<Passage>,
}

impl Comparison {
    pub fn load(root: &Path, book: &Book, version: &Snapshot, scene: &str) -> Result<Self> {
        let (scene, baseline, before, after) = crate::Reader::with_snapshot_lock(root, || {
            check_book(root, book)?;
            let selected = &book.scenes[position(book, scene)?];
            let (revision, before) = Book::snapshot_scene(root, version, scene)?;
            let after = selected.read(root)?;
            ensure!(
                before.len().max(after.len()) <= 2 * 1024 * 1024,
                "Compare scenes up to 2 MiB. Use a saved selection for larger scenes."
            );
            Ok((
                selected.clone(),
                Baseline {
                    version: version.clone(),
                    revision,
                },
                before,
                after,
            ))
        })?;
        let passages = changes(&before, &after)?;
        Ok(Self {
            root: root.to_owned(),
            base: baseline,
            scene,
            revision: digest(&after),
            passages,
        })
    }
    pub fn passages(&self) -> &[Passage] {
        &self.passages
    }
    pub fn version(&self) -> &Snapshot {
        &self.base.version
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn draft(&self, index: usize) -> Result<Change> {
        let p = self.passages.get(index).context("Unknown passage")?;
        ensure!(
            !p.after.trim().is_empty(),
            "A deletion has no current evidence."
        );
        ensure!(
            p.after.len() <= 4096,
            "Select a shorter passage in the scene."
        );
        Ok(Change {
            property: String::new(),
            value: p.after.trim().to_owned(),
            day: self.scene.day,
            audience: Audience::Author,
            scene: self.scene.id.clone(),
            span: p.span,
            revision: self.revision.clone(),
            reveal: self.scene.id.clone(),
        })
    }

    pub(super) fn validate(
        &self,
        root: &Path,
        book: &Book,
        changes: &[(Change, Option<Reference>)],
    ) -> Result<Baseline> {
        ensure!(
            self.root == root && self.scene == book.scenes[position(book, &self.scene.id)?],
            "Scene changed. Compare passages again."
        );
        self.base.check(root, &self.scene.id)?;
        for (c, _) in changes {
            ensure!(
                c.scene == self.scene.id
                    && c.revision == self.revision
                    && self.passages.iter().any(|p| !p.after.trim().is_empty()
                        && p.after.len() <= 4096
                        && p.span == c.span),
                "Select evidence from the compared passages."
            );
        }
        Ok(self.base.clone())
    }
}

fn changes(before: &str, after: &str) -> Result<Vec<Passage>> {
    let old: Vec<_> = before.split_inclusive('\n').collect();
    let new: Vec<_> = after.split_inclusive('\n').collect();
    ensure!(
        old.len().max(new.len()) <= 50_000,
        "Too many lines for passage review."
    );
    let diff = TextDiff::configure()
        .timeout(std::time::Duration::from_millis(350))
        .diff_slices(&old, &new);
    let mut offset = 0;
    let mut out = Vec::new();
    for op in diff.ops() {
        let previous = &old[op.old_range()];
        let current = &new[op.new_range()];
        if op.tag() == DiffTag::Equal {
            offset += current
                .iter()
                .map(|line| line.chars().count())
                .sum::<usize>();
            continue;
        }
        for i in 0..previous.len().max(current.len()) {
            let line = current.get(i).copied().unwrap_or_default();
            let from = previous
                .get(i)
                .copied()
                .unwrap_or_default()
                .trim_end_matches(['\r', '\n']);
            let to = line.trim_end_matches(['\r', '\n']);
            let span = [offset, offset + to.chars().count()];
            offset += line.chars().count();
            if from != to {
                out.push(Passage {
                    before: from.into(),
                    after: to.into(),
                    span,
                });
            }
        }
    }
    Ok(out)
}
