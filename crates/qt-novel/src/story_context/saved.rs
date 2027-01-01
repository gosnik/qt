//! Local revalidation records. Nothing in a saved record can specify a file,
//! select an audience, invoke a provider or restore an approval.
use super::*;
use serde::Deserialize;
mod impact;
pub use impact::{PreviewAccess, PreviewReport, TaskImpact, preview_report};
const DIR: &str = ".qt/novelist/task-previews";
const MAX_RECORD: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) enum Step {
    Passage(usize, usize),
    Incoming(usize),
    Planning(usize),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    schema: u8,
    #[serde(default)]
    inputs: Option<impact::Inputs>,
    slot: String,
    controls: String,
    working: String,
    model: String,
    base: String,
    steps: Vec<Step>,
    result: String,
}

fn stamp(value: impl Serialize) -> Result<String> {
    Ok(digest(&serde_json::to_string(&value)?))
}

impl Preview {
    fn stamp(&self) -> Result<String> {
        // The provider projection omits provenance. Include the local
        // revisions too, even if the visible excerpt happens to be identical.
        let sections = self
            .sections
            .iter()
            .chain(self.incoming.values())
            .chain(self.planning.iter())
            .map(|s| stamp((s, &s.sources, &s.decisions, s.evidence)))
            .collect::<Result<Vec<_>>>()?;
        stamp((
            SYSTEM,
            &self.prompt,
            &self.pin,
            self.library_revision,
            self.omitted,
            &self.divergent,
            &self.dependencies,
            self.sections.len(),
            self.incoming.keys().collect::<Vec<_>>(),
            sections,
        ))
    }
}

impl Request {
    fn saved_slot(&self, root: &Path) -> Result<String> {
        let o = &self.options;
        ensure!(
            !o.semantic && o.ranking.is_none() && o.active.is_none(),
            "Use a saved route and turn off semantic search before saving or reopening."
        );
        stamp((
            root,
            &self.path,
            self.span,
            o.task,
            &o.audience,
            &o.route,
            &o.shared_with,
        ))
    }
    fn controls(&self) -> Result<String> {
        let o = &self.options;
        stamp((
            &o.query,
            &o.excluded,
            o.examples,
            o.facts,
            o.style,
            o.summaries,
        ))
    }

    pub fn save_preview(
        &self,
        root: &Path,
        shown: &Preview,
        provider: &str,
        model: &str,
    ) -> Result<()> {
        let slot = self.saved_slot(root)?;
        ensure!(
            shown.request.as_ref() == self && shown.root == root,
            "Preview belongs to a different task or project."
        );
        // Advisory disk stamps can be expensive. Only exact replay and the
        // atomic record replacement need the exclusive manuscript lock.
        let inputs = impact::Inputs::capture(root, shown)?;
        crate::with_book_lock(root, |root| {
            let base = self.build(root)?;
            let base_stamp = base.stamp()?;
            let fresh = self.replay_from(base, shown)?;
            let record = Saved {
                schema: 2,
                inputs: Some(inputs),
                slot: slot.clone(),
                working: digest(&self.prose),
                controls: self.controls()?,
                model: stamp((provider, model, self.context_window, self.output_reserve))?,
                base: base_stamp,
                steps: fresh.additions.iter().map(Expansion::step).collect(),
                result: fresh.stamp()?,
            };
            let path = root.join(format!("{DIR}/{slot}.json"));
            let bytes = serde_json::to_vec(&record)?;
            ensure!(
                bytes.len() <= MAX_RECORD,
                "Too many dependencies to save this preview."
            );
            crate::book::atomic_write(&path, &bytes)
        })
    }

    pub fn reopen_preview(&self, root: &Path, provider: &str, model: &str) -> Result<Preview> {
        let slot = self.saved_slot(root)?;
        Reader::with_snapshot_lock(root, || {
            let path = PathBuf::from(format!("{DIR}/{slot}.json"));
            let record = load(root, &path, &slot)?;
            ensure!(
                record.controls == self.controls()?,
                "Search, exclusions or source settings differ. Restore the original settings or prepare a new preview."
            );
            ensure!(
                record.model == stamp((provider, model, self.context_window, self.output_reserve))?,
                "Model or budget changed. Prepare a fresh preview."
            );
            ensure!(
                record.working == digest(&self.prose),
                "Working passage changed. Prepare a fresh preview."
            );
            let mut fresh = self.build(root)?;
            ensure!(
                fresh.stamp()? == record.base,
                "Saved evidence changed. Prepare a fresh preview."
            );
            for step in record.steps {
                let link = match step {
                    Step::Passage(i, j) => fresh.expansion(i, j),
                    Step::Incoming(i) => fresh.incoming_event(i),
                    Step::Planning(i) => fresh.planning_expansion(i),
                }
                .context("Saved source unavailable. Prepare a fresh preview.")?;
                fresh.append(&link)?;
            }
            ensure!(
                fresh.stamp()? == record.result,
                "Expanded evidence changed. Prepare a fresh preview."
            );
            Ok(fresh)
        })
    }
}

fn load(root: &Path, path: &Path, slot: &str) -> Result<Saved> {
    let absolute = root.join(path);
    crate::book::ensure_no_symlink_components(&absolute)?;
    let meta = fs::symlink_metadata(&absolute)
        .context("No saved preview for this file, selection, task, viewpoint and route.")?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_RECORD as u64,
        "Invalid saved preview size."
    );
    let data = read(root, path)?.context("Saved preview disappeared.")?;
    ensure!(data.len() <= MAX_RECORD, "Invalid saved preview size.");
    let record: Saved = serde_json::from_str(&data)?;
    ensure!(
        matches!(
            (record.schema, record.inputs.is_some()),
            (1, false) | (2, true)
        ) && record.slot == slot
            && record.steps.len() <= 48,
        "Invalid saved preview."
    );
    Ok(record)
}
