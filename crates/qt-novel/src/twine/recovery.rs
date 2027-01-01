//! Private working copy. Persist source and logical identities, never parser
//! offsets, pending decisions, test overrides, player state or permissions.
use super::{arrange::Step, source::TwineSource};
use crate::book::{atomic_write, ensure_no_symlink_components, sync_directory};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Mutex, MutexGuard};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct TwineDraft {
    pub source: Arc<TwineSource>,
    pub path: PathBuf,
    pub selected: usize,
    pub edits: BTreeMap<String, String>,
    pub exported: Option<Arc<TwineSource>>,
}

type RecoveredDraft = (TwineDraft, Option<[usize; 2]>);

impl TwineDraft {
    fn valid_selection(&self, selection: Option<[usize; 2]>) -> Option<[usize; 2]> {
        let passage = self.source.passages.get(self.selected)?;
        selection.filter(|[anchor, head]| {
            let text = self.edits.get(&passage.name).unwrap_or(&passage.body);
            *anchor.max(head) <= text.chars().count()
        })
    }

    pub fn current_on_disk(&self) -> Result<bool> {
        self.source.matches_disk(&self.path)
    }

    /// Project the subsequent working edits onto the immutable exported
    /// version. The original draft is retained until comparison is applied.
    pub fn from_export(&self) -> Result<Self> {
        let export = self.exported.as_ref().context("Export a Twee file first")?;
        ensure!(
            self.source.steps.starts_with(&export.steps),
            "The export belongs to another draft"
        );
        let mut base = TwineSource::parse(export.original())?;
        for p in &mut base.passages {
            let saved = export
                .passages
                .iter()
                .find(|q| q.name == p.name)
                .context("Exported passage missing")?;
            p.id.clone_from(&saved.id);
            base.external_ids.insert(p.name.clone(), p.id.clone());
        }
        for step in &self.source.steps[export.steps.len()..] {
            base = base.arrange(&BTreeMap::new(), step.edit.clone())?.0;
        }
        ensure!(
            base.passages.len() == self.source.passages.len(),
            "Exported passage set changed"
        );
        let mut edits = BTreeMap::new();
        for p in &base.passages {
            let current = self
                .source
                .passages
                .iter()
                .find(|q| q.id == p.id && q.name == p.name)
                .context("Exported identity changed")?;
            let text = self.edits.get(&p.name).unwrap_or(&current.body);
            if text != &p.body {
                edits.insert(p.name.clone(), text.clone());
            }
        }
        Ok(Self {
            source: Arc::new(base),
            path: self.path.clone(),
            edits,
            selected: self.selected,
            exported: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    text: String,
    revision: [u8; 32],
    parts: Vec<PathBuf>,
    passages: Vec<(String, Option<usize>)>,
    external: BTreeMap<String, String>,
    steps: Vec<Step>,
}

fn relative(path: &Path) -> Result<&Path> {
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(
                |c| matches!(c,Component::Normal(part) if !part.to_string_lossy().starts_with('.'))
            ),
        "Invalid recovery source path"
    );
    ensure!(
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(
                e.to_ascii_lowercase().as_str(),
                "tw" | "twee" | "html" | "htm"
            )),
        "Invalid recovery source type"
    );
    Ok(path)
}

impl Source {
    fn capture(root: &Path, source: &TwineSource) -> Result<Self> {
        Ok(Self {
            text: source.original().to_owned(),
            revision: source.disk_revision,
            parts: source
                .parts
                .iter()
                .map(|p| Ok(relative(p.strip_prefix(root)?)?.to_owned()))
                .collect::<Result<_>>()?,
            passages: source
                .passages
                .iter()
                .map(|p| (p.id.clone(), p.part))
                .collect(),
            external: source.external_ids.clone(),
            steps: source.steps.clone(),
        })
    }

    fn restore(self, root: &Path, path: &Path) -> Result<Arc<TwineSource>> {
        let mut source = TwineSource::parse(&self.text)?;
        ensure!(
            source.passages.len() == self.passages.len()
                && self.passages.len() <= 512
                && self.steps.len() <= 128
                && self.parts.len() <= 128
                && self.external.len() <= 512,
            "Invalid recovery source size"
        );
        let mut parts = BTreeSet::new();
        for p in self.parts {
            ensure!(parts.insert(p.clone()), "Duplicate source file");
            source.parts.push(root.join(relative(&p)?));
        }
        ensure!(
            source.parts.is_empty() || (source.parts.len() >= 2 && source.parts[0] == path),
            "Invalid primary source"
        );
        let valid_id = |id: &str| {
            id.strip_prefix("scene-")
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|v| v.is_ascii_hexdigit()))
        };
        let mut ids = BTreeSet::new();
        for (p, (id, part)) in source.passages.iter_mut().zip(self.passages) {
            ensure!(
                p.within_preview_limit()
                    && valid_id(&id)
                    && ids.insert(id.clone())
                    && part.is_none_or(|i| i < source.parts.len()),
                "Invalid passage in recovery"
            );
            p.id = id;
            p.part = part;
        }
        ensure!(
            self.external.values().all(|id| valid_id(id)),
            "Invalid recovered rename"
        );
        source.external_ids = self.external;
        source.steps = self.steps;
        source.disk_revision = self.revision;
        Ok(Arc::new(source))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    project: String,
    path: PathBuf,
    source: Source,
    exported: Option<Source>,
    selected: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<[usize; 2]>,
    edits: BTreeMap<String, String>,
}

/// One writer for the lifetime of the open project panel. Callers hold the
/// current package lease around each load, write and discard.
pub struct TwineRecovery {
    root: PathBuf,
    project: String,
    file: PathBuf,
    lock: File,
    expected: Mutex<Option<[u8; 32]>>,
}

impl Drop for TwineRecovery {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

impl TwineRecovery {
    pub fn open(directory: &Path, root: &Path, project: &str) -> Result<Self> {
        ensure!(
            !project.is_empty()
                && project
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "Invalid recovery project"
        );
        let file = directory.join(format!("{project}.twine.json"));
        let lease = file.with_extension("lock");
        ensure_no_symlink_components(&lease)?;
        std::fs::create_dir_all(directory)?;
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lease)?;
        lock.try_lock()
            .context("Another window owns story recovery")?;
        Ok(Self {
            root: root.to_owned(),
            project: project.into(),
            file,
            expected: Mutex::new(None),
            lock,
        })
    }

    pub fn save(&self, draft: &TwineDraft) -> Result<()> {
        self.save_with_selection(draft, None)
    }

    /// Anchor and active end in Unicode scalar offsets within the selected working passage.
    pub fn save_with_selection(
        &self,
        draft: &TwineDraft,
        selection: Option<[usize; 2]>,
    ) -> Result<()> {
        let record = Record {
            selection: draft.valid_selection(selection),
            version: 1,
            project: self.project.clone(),
            path: relative(draft.path.strip_prefix(&self.root)?)?.to_owned(),
            source: Source::capture(&self.root, &draft.source)?,
            exported: draft
                .exported
                .as_ref()
                .map(|v| Source::capture(&self.root, v))
                .transpose()?,
            selected: draft
                .source
                .passages
                .get(draft.selected)
                .context("Invalid selected passage")?
                .id
                .clone(),
            edits: draft.edits.clone(),
        };
        let bytes = serde_json::to_vec(&record)?;
        ensure!(bytes.len() <= LIMIT, "Story recovery exceeds 96 MiB");
        let mut revision = self.check_revision()?;
        atomic_write(&self.file, &bytes)?;
        *revision = Some(Sha256::digest(&bytes).into());
        Ok(())
    }

    fn check_revision(&self) -> Result<MutexGuard<'_, Option<[u8; 32]>>> {
        let revision = self
            .expected
            .lock()
            .map_err(|_| anyhow::anyhow!("Recovery lock unavailable"))?;
        let actual = self
            .read()?
            .map(|data| <[u8; 32]>::from(Sha256::digest(&data)));
        ensure!(
            *revision == actual,
            "Recovery copy changed outside this window. Reopen the project before replacing it."
        );
        Ok(revision)
    }

    fn read(&self) -> Result<Option<Vec<u8>>> {
        ensure_no_symlink_components(&self.file)?;
        if !self.file.try_exists()? {
            return Ok(None);
        }
        ensure!(self.file.is_file(), "Invalid story recovery file");
        let mut bytes = Vec::new();
        File::open(&self.file)?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= LIMIT, "Oversized story recovery");
        Ok(Some(bytes))
    }

    pub fn load(&self) -> Result<Option<TwineDraft>> {
        Ok(self.load_with_selection()?.map(|(draft, _)| draft))
    }

    pub fn load_with_selection(&self) -> Result<Option<RecoveredDraft>> {
        let mut revision = self
            .expected
            .lock()
            .map_err(|_| anyhow::anyhow!("Recovery lock unavailable"))?;
        let Some(bytes) = self.read()? else {
            return Ok(None);
        };
        let record: Record = serde_json::from_slice(&bytes)?;
        ensure!(
            record.version == 1 && record.project == self.project,
            "Recovery belongs to another project or version"
        );
        let path = self.root.join(relative(&record.path)?);
        let source = record.source.restore(&self.root, &path)?;
        let selected = source
            .passages
            .iter()
            .position(|p| p.id == record.selected)
            .context("Unknown recovered selection")?;
        for (name, text) in &record.edits {
            let p = source
                .passages
                .iter()
                .find(|p| &p.name == name)
                .context("Unknown recovered passage")?;
            ensure!(
                text.chars().count() <= p.body_limit(),
                "Oversized recovered edit"
            );
        }
        let exported = record
            .exported
            .map(|v| v.restore(&self.root, &path))
            .transpose()?;
        if let Some(base) = &exported {
            ensure!(
                base.metadata()["ifid"] == source.metadata()["ifid"]
                    && base.disk_revision == source.disk_revision
                    && base.parts == source.parts
                    && source.steps.starts_with(&base.steps),
                "Mismatched export recovery"
            );
        }
        *revision = Some(Sha256::digest(&bytes).into());
        let draft = TwineDraft {
            source,
            path,
            selected,
            edits: record.edits,
            exported,
        };
        let selection = draft.valid_selection(record.selection);
        Ok(Some((draft, selection)))
    }

    pub fn clear(&self) -> Result<()> {
        let mut revision = self.check_revision()?;
        if self.file.try_exists()? {
            std::fs::remove_file(&self.file)?;
            sync_directory(self.file.parent().context("Missing recovery directory")?)?;
            *revision = None;
        }
        Ok(())
    }
}

mod route_pin;
pub use route_pin::{
    TwineRouteClaim, TwineRouteEvidence, TwineRouteMemory, TwineRoutePin, TwineRouteRecord,
};
