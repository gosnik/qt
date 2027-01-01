//! Mutation approval: `execute` runs file writes and commands immediately,
//! `queue` parks them in a [`MutationQueue`] until the user approves them.
//!
//! Follows the archived qt `ToolMutationQueue` (`archived/src/tools/models.cpp`)
//! and `require_mutation_approval` (`tool_validation.cpp`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::{ToolContext, ToolOutput};

#[cfg(windows)]
mod private_dir;
#[cfg(windows)]
pub use private_dir::create as create_private_directory;

/// Whether mutating tool calls run immediately or wait for approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MutationPolicy {
    #[default]
    Execute,
    Queue,
}

/// What a queued mutation would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationKind {
    Command,
    FileAppend,
    FileEdit,
    FileWrite,
}

impl MutationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MutationKind::Command => "command",
            MutationKind::FileAppend => "file_append",
            MutationKind::FileEdit => "file_edit",
            MutationKind::FileWrite => "file_write",
        }
    }
}

/// A tool call waiting for approval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingMutation {
    pub id: String,
    pub kind: MutationKind,
    pub tool_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    pub summary: String,
    pub arguments: Value,
}

#[derive(Default)]
struct QueueState {
    pending: Vec<PendingMutation>,
    approved: HashMap<String, PendingMutation>,
    sessions: HashMap<String, String>,
    /// Local file fingerprints at the point an approval was requested. This is
    /// private to the review and its on-disk checkpoint.
    file_revisions: HashMap<String, BTreeMap<PathBuf, FileRevision>>,
    checkpoint_root: Option<PathBuf>,
    checkpoints: HashMap<String, Checkpoint>,
    next_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checkpoint {
    checkpoint_id: String,
    changeset_id: String,
    entries: Vec<CheckpointEntry>,
    complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckpointEntry {
    path: PathBuf,
    before: FileRevision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backup: Option<String>,
    post: Option<FileRevision>,
}

/// Content evidence for review, checkpoints and conflict-safe restoration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum FileRevision {
    Missing,
    Present { bytes: u64, fingerprint: [u8; 32] },
}

impl FileRevision {
    fn summary(&self) -> String {
        match self {
            Self::Missing => "new file".into(),
            Self::Present { bytes, fingerprint } => format!(
                "{bytes} bytes, content fingerprint {}",
                fingerprint[..8]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            ),
        }
    }
}

/// Thread-safe queue of mutations awaiting approval.
#[derive(Default)]
pub struct MutationQueue {
    state: Mutex<QueueState>,
    commit_gate: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl MutationQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure private on-disk storage for local queued-mutation backups.
    /// The caller owns choosing an engine/project-unique directory.
    pub fn set_checkpoint_root(&self, root: PathBuf) {
        self.lock().checkpoint_root = Some(root);
    }

    /// Opaque provenance for a completed local change. No paths or file
    /// contents are exposed by this lookup.
    pub fn checkpoint_ids(&self, id: &str) -> Option<(String, String)> {
        let state = self.lock();
        let checkpoint = state.checkpoints.get(id).filter(|c| c.complete)?;
        Some((
            checkpoint.changeset_id.clone(),
            checkpoint.checkpoint_id.clone(),
        ))
    }

    pub fn can_undo(&self, id: &str) -> bool {
        self.lock()
            .checkpoints
            .get(id)
            .is_some_and(|checkpoint| checkpoint.complete)
    }

    /// Undo a completed local file mutation only if every touched path still
    /// matches its post-commit revision. This deliberately refuses blind
    /// overwrite of user changes.
    pub async fn undo(&self, id: &str) -> Result<(), String> {
        let _commit_guard = self.commit_gate.lock().await;
        let (root, checkpoint) = {
            let state = self.lock();
            (
                state.checkpoint_root.clone(),
                state.checkpoints.get(id).cloned(),
            )
        };
        let root = root.ok_or_else(|| "checkpoint storage is not configured".to_string())?;
        let checkpoint = checkpoint.ok_or_else(|| "no undo checkpoint for mutation".to_string())?;
        if !checkpoint.complete {
            return Err("mutation checkpoint was not completed".into());
        }
        self.verify_applied(id).await?;
        for entry in &checkpoint.entries {
            if let Some(name) = &entry.backup
                && file_revision(&checkpoint_dir(&root, id)?.join(name))
                    .await
                    .map_err(|e| e.to_string())?
                    != entry.before
            {
                return Err("checkpoint backup changed".into());
            }
        }
        for entry in &checkpoint.entries {
            guarded_restore(&root, id, entry).await?;
        }
        let mut state = self.lock();
        state.checkpoints.remove(id);
        Ok(())
    }

    /// Confirm that the filesystem still contains exactly the content written
    /// by this checkpointed decision before a caller continues from it.
    pub async fn verify_applied(&self, id: &str) -> Result<(), String> {
        let checkpoint = self
            .lock()
            .checkpoints
            .get(id)
            .cloned()
            .ok_or_else(|| "no checkpoint for mutation".to_string())?;
        if !checkpoint.complete {
            return Err("mutation checkpoint was not completed".into());
        }
        for entry in checkpoint.entries {
            self.verify_displaced(id, &entry).await?;
            let current = file_revision(&entry.path)
                .await
                .map_err(|e| e.to_string())?;
            if entry.post.as_ref() != Some(&current) {
                return Err(format!("{} changed after commit", entry.path.display()));
            }
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn begin_checkpoint(
        &self,
        id: &str,
        changeset_id: Option<&str>,
        revisions: &BTreeMap<PathBuf, FileRevision>,
    ) -> Result<bool, String> {
        let root = match self.lock().checkpoint_root.clone() {
            Some(root) => root,
            None => return Ok(false),
        };
        let dir = checkpoint_dir(&root, id)?;
        if let Some(parent) = root.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| e.to_string())?;
        }
        match create_private_dir(&root).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = tokio::fs::symlink_metadata(&root)
                    .await
                    .map_err(|e| e.to_string())?;
                if !meta.is_dir() {
                    return Err("Invalid checkpoint root".into());
                }
                set_private_permissions(&root, true).await?;
            }
            Err(e) => return Err(e.to_string()),
        }
        create_private_dir(&dir)
            .await
            .map_err(|e| format!("cannot create checkpoint directory: {e}"))?;
        let mut entries = Vec::with_capacity(revisions.len());
        for (index, (path, expected)) in revisions.iter().enumerate() {
            let current = file_revision(path).await.map_err(|e| e.to_string())?;
            if &current != expected {
                return Err(format!(
                    "{} changed before checkpoint creation",
                    path.display()
                ));
            }
            let backup = if matches!(expected, FileRevision::Present { .. }) {
                let name = format!("{index}.bak");
                let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
                if revision_from_bytes(&bytes) != *expected {
                    return Err(format!("{} changed while backing up", path.display()));
                }
                let backup_path = dir.join(&name);
                let mut backup_file = tokio::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&backup_path)
                    .await
                    .map_err(|e| e.to_string())?;
                backup_file
                    .write_all(&bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                backup_file.flush().await.map_err(|e| e.to_string())?;
                backup_file.sync_all().await.map_err(|e| e.to_string())?;
                set_private_permissions(&backup_path, false).await?;
                Some(name)
            } else {
                None
            };
            entries.push(CheckpointEntry {
                path: path.clone(),
                before: expected.clone(),
                mode: if matches!(expected, FileRevision::Present { .. }) {
                    file_mode(path).await?
                } else {
                    None
                },
                backup,
                post: None,
            });
        }
        let checkpoint = Checkpoint {
            checkpoint_id: format!("{:032x}", rand::random::<u128>()),
            changeset_id: changeset_id
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{:032x}", rand::random::<u128>())),
            entries,
            complete: false,
        };
        write_checkpoint_manifest(&dir, &checkpoint).await?;
        self.lock().checkpoints.insert(id.to_string(), checkpoint);
        Ok(true)
    }

    fn displaced_path(&self, id: &str, path: &Path) -> Result<PathBuf, String> {
        let state = self.lock();
        let root = state
            .checkpoint_root
            .as_deref()
            .ok_or("missing checkpoint root")?;
        let index = state
            .checkpoints
            .get(id)
            .and_then(|c| c.entries.iter().position(|e| e.path == path))
            .ok_or("missing checkpoint target")?;
        Ok(checkpoint_dir(root, id)?.join(format!("{index}.original")))
    }

    async fn verify_displaced(&self, id: &str, entry: &CheckpointEntry) -> Result<(), String> {
        if entry.backup.is_some() {
            let displaced = self.displaced_path(id, &entry.path)?;
            let observed = file_revision(&displaced).await.map_err(|e| e.to_string())?;
            if observed != FileRevision::Missing && observed != entry.before {
                return Err(format!(
                    "External edits to {} saved in {}",
                    entry.path.display(),
                    displaced.display()
                ));
            }
        }
        Ok(())
    }

    async fn finish_checkpoint(&self, id: &str) -> std::io::Result<()> {
        let (root, mut checkpoint) = {
            let state = self.lock();
            let Some(root) = state.checkpoint_root.clone() else {
                return Ok(());
            };
            let checkpoint = state
                .checkpoints
                .get(id)
                .cloned()
                .ok_or_else(|| std::io::Error::other("checkpoint missing"))?;
            (root, checkpoint)
        };
        for entry in &checkpoint.entries {
            self.verify_displaced(id, entry)
                .await
                .map_err(std::io::Error::other)?;
            let post = entry
                .post
                .as_ref()
                .ok_or_else(|| std::io::Error::other("checkpoint has unapplied target"))?;
            if file_revision(&entry.path).await? != *post {
                return Err(std::io::Error::other(
                    "file changed before checkpoint finalization",
                ));
            }
        }
        checkpoint.complete = true;
        let dir = checkpoint_dir(&root, id).map_err(std::io::Error::other)?;
        write_checkpoint_manifest(&dir, &checkpoint)
            .await
            .map_err(std::io::Error::other)?;
        self.lock().checkpoints.insert(id.to_string(), checkpoint);
        Ok(())
    }

    fn record_post(&self, id: &str, path: &Path, intended: FileRevision) -> std::io::Result<()> {
        let mut state = self.lock();
        let entry = state
            .checkpoints
            .get_mut(id)
            .and_then(|checkpoint| {
                checkpoint
                    .entries
                    .iter_mut()
                    .find(|entry| entry.path == path)
            })
            .ok_or_else(|| std::io::Error::other("checkpoint target missing"))?;
        entry.post = Some(intended);
        Ok(())
    }

    async fn abort_checkpoint(&self, id: &str) -> Result<(), String> {
        let (root, checkpoint) = {
            let state = self.lock();
            (
                state.checkpoint_root.clone(),
                state.checkpoints.get(id).cloned(),
            )
        };
        let (Some(root), Some(checkpoint)) = (root, checkpoint) else {
            return Ok(());
        };
        // A later save to one target must not strand independent edits to
        // other files. Each restore still checks its own exact postimage.
        let mut conflicts = Vec::new();
        for entry in &checkpoint.entries {
            if entry.post.is_some()
                && let Err(error) = guarded_restore(&root, id, entry).await
            {
                conflicts.push(error);
            }
        }
        if conflicts.is_empty() {
            return Ok(());
        }
        Err(format!(
            "Change partially applied. {}. Recovery copies retained in {}",
            conflicts.join(". "),
            checkpoint_dir(&root, id)?.display()
        ))
    }

    /// Add a mutation, assigning `mutation-<n>` when it has no id.
    pub fn enqueue(&self, mutation: PendingMutation) -> String {
        self.enqueue_checked(mutation, BTreeMap::new(), None)
    }

    fn enqueue_checked(
        &self,
        mut mutation: PendingMutation,
        revisions: BTreeMap<PathBuf, FileRevision>,
        session: Option<&str>,
    ) -> String {
        let mut state = self.lock();
        while mutation.id.is_empty()
            || state.pending.iter().any(|m| m.id == mutation.id)
            || state.approved.contains_key(&mutation.id)
            || state.checkpoints.contains_key(&mutation.id)
        {
            state.next_id += 1;
            mutation.id = format!("mutation-{}", state.next_id);
        }
        let id = mutation.id.clone();
        if !revisions.is_empty() {
            state.file_revisions.insert(id.clone(), revisions);
        }
        if let Some(session) = session {
            state.sessions.insert(id.clone(), session.to_owned());
        }
        state.pending.push(mutation);
        id
    }

    #[cfg(test)]
    pub(crate) async fn hold_commit(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.commit_gate.clone().lock_owned().await
    }

    pub(crate) fn approved(&self, id: &str) -> Option<PendingMutation> {
        self.lock().approved.get(id).cloned()
    }

    pub(super) fn authorizes(&self, mutation: &PendingMutation) -> bool {
        self.lock().approved.get(&mutation.id) == Some(mutation)
    }

    /// Approve a pending mutation and return it so the caller can re-run the
    /// tool with [`ToolContext::with_approved_mutation`].
    pub fn approve(&self, id: &str) -> Option<PendingMutation> {
        self.approve_for_session(id, None, false)
    }

    pub(crate) fn approve_for_session(
        &self,
        id: &str,
        session: Option<&str>,
        reviewed: bool,
    ) -> Option<PendingMutation> {
        let mut state = self.lock();
        let index = state.pending.iter().position(|m| m.id == id)?;
        if let Some(owner) = state.sessions.get(id)
            && (Some(owner.as_str()) != session
                || (state.pending[index].call_id.is_some() && !reviewed))
        {
            return None;
        }
        let mutation = state.pending.remove(index);
        state.approved.insert(mutation.id.clone(), mutation.clone());
        Some(mutation)
    }

    /// Drop a pending mutation. Returns `false` for unknown ids.
    pub fn reject(&self, id: &str) -> bool {
        let mut state = self.lock();
        match state.pending.iter().position(|m| m.id == id) {
            Some(index) => {
                state.pending.remove(index);
                state.file_revisions.remove(id);
                state.sessions.remove(id);
                true
            }
            None => false,
        }
    }

    pub fn is_approved(&self, id: &str) -> bool {
        self.lock().approved.contains_key(id)
    }

    /// Consume an approval; each approval authorises one execution.
    pub fn take_approval(&self, id: &str) -> bool {
        let mut state = self.lock();
        let approved = state.approved.remove(id).is_some();
        if approved {
            state.file_revisions.remove(id);
            state.sessions.remove(id);
        }
        approved
    }

    /// Conversation that requested this tool call, when supplied by the agent loop.
    pub fn session(&self, id: &str) -> Option<String> {
        self.lock().sessions.get(id).cloned()
    }

    pub fn find(&self, id: &str) -> Option<PendingMutation> {
        self.lock().pending.iter().find(|m| m.id == id).cloned()
    }

    pub fn pending(&self) -> Vec<PendingMutation> {
        self.lock().pending.clone()
    }

    /// Minimal approval-list data suitable for durable/UI review state.
    /// Arguments and file content never leave the queue through this API.
    pub fn review_items(&self) -> Vec<(String, MutationKind)> {
        self.lock()
            .pending
            .iter()
            .map(|mutation| (mutation.id.clone(), mutation.kind))
            .collect()
    }

    /// Human-readable, non-content revision evidence for a queued local file
    /// mutation. The value remains absent for non-file mutations and after
    /// rejection or one-shot approval consumption.
    pub fn base_revision(&self, id: &str) -> Option<String> {
        self.lock().file_revisions.get(id).map(|files| {
            files
                .iter()
                .map(|(path, rev)| format!("{} · {}", path.display(), rev.summary()))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    pub fn len(&self) -> usize {
        self.lock().pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn has_unfinished(&self) -> bool {
        let state = self.lock();
        !state.pending.is_empty() || !state.approved.is_empty()
    }
}

async fn write_checkpoint_manifest(dir: &Path, checkpoint: &Checkpoint) -> Result<(), String> {
    let path = dir.join("manifest.json");
    let temporary = dir.join("manifest.json.tmp");
    let contents = serde_json::to_vec(checkpoint).map_err(|e| e.to_string())?;
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)
        .await
        .map_err(|e| e.to_string())?;
    file.write_all(&contents).await.map_err(|e| e.to_string())?;
    file.flush().await.map_err(|e| e.to_string())?;
    file.sync_all().await.map_err(|e| e.to_string())?;
    set_private_permissions(&temporary, false).await?;
    tokio::fs::rename(temporary, path)
        .await
        .map_err(|e| e.to_string())
}

async fn set_private_permissions(path: &Path, directory: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        tokio::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(if directory { 0o700 } else { 0o600 }),
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = (path, directory);
    Ok(())
}

async fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || private_dir::create(&path)).await?
    }
    #[cfg(not(windows))]
    {
        let mut builder = tokio::fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(path).await
    }
}

async fn quarantine_target(path: &Path, id: &str, index: usize) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "target has no parent".to_string())?;
    for attempt in 0..16u32 {
        let dir = parent.join(format!(".qt-undo-{id}-{index}-{attempt}"));
        // On Windows the staged file becomes the live file by hard link.
        // Keep its normal project inheritance separate from the backup ACL.
        #[cfg(windows)]
        let created = tokio::fs::create_dir(&dir).await;
        #[cfg(not(windows))]
        let created = create_private_dir(&dir).await;
        match created {
            Ok(()) => return Ok(dir.join("entry")),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("cannot create undo quarantine: {error}")),
        }
    }
    Err("cannot allocate unique undo quarantine".into())
}

fn checkpoint_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    let valid = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err("invalid checkpoint id".into());
    }
    Ok(root.join(id))
}

/// Revalidate an applied entry and restore its preimage without ever replacing
/// a path that appeared after the revalidation.
async fn guarded_restore(root: &Path, id: &str, entry: &CheckpointEntry) -> Result<(), String> {
    let post = entry
        .post
        .as_ref()
        .ok_or_else(|| "checkpoint target was not applied".to_string())?;
    if file_revision(&entry.path)
        .await
        .map_err(|e| e.to_string())?
        != *post
    {
        return Err(format!(
            "cannot restore {} because it changed",
            entry.path.display()
        ));
    }
    let bytes = if let Some(name) = &entry.backup {
        let bytes = tokio::fs::read(checkpoint_dir(root, id)?.join(name))
            .await
            .map_err(|e| e.to_string())?;
        if revision_from_bytes(&bytes) != entry.before {
            return Err("checkpoint backup changed".into());
        }
        Some(bytes)
    } else {
        None
    };
    FileApproval::publish(
        &entry.path,
        post,
        bytes.as_deref().map(|b| (b, false)),
        entry.mode,
        None,
    )
    .await
    .map_err(|e| format!("Cannot restore {}: {e}", entry.path.display()))
}

// Exchange two existing names in a single filesystem operation. A crash
// cannot leave the destination missing between moving it and publishing.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn exchange_files(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt as _};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: both NUL-terminated paths live through the synchronous syscall.
    let result = unsafe {
        #[cfg(target_os = "linux")]
        {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_EXCHANGE,
            )
        }
        #[cfg(target_os = "macos")]
        {
            libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP)
        }
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

async fn file_mode(path: &Path) -> Result<Option<u32>, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        return Ok(Some(
            tokio::fs::metadata(path)
                .await
                .map_err(|e| e.to_string())?
                .permissions()
                .mode(),
        ));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(None)
    }
}

async fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .await
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

async fn file_revision(path: &Path) -> Result<FileRevision, std::io::Error> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) if !metadata.is_file() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        Ok(_) | Err(_) => {}
    }
    match tokio::fs::File::open(path).await {
        Ok(mut file) => fingerprint(&mut file).await,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(FileRevision::Missing),
        Err(error) => Err(error),
    }
}

async fn fingerprint(file: &mut tokio::fs::File) -> std::io::Result<FileRevision> {
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hasher.update(&buffer[..read]);
    }
    Ok(FileRevision::Present {
        bytes,
        fingerprint: hasher.finalize().into(),
    })
}

fn revision_from_bytes(bytes: &[u8]) -> FileRevision {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    FileRevision::Present {
        bytes: bytes.len() as u64,
        fingerprint: hasher.finalize().into(),
    }
}

/// Carry the verified revisions through the final write, even after consuming
/// the one-shot approval. Immediate execution retains the original I/O path.
pub(super) struct FileApproval {
    revisions: Option<BTreeMap<PathBuf, FileRevision>>,
    checkpoint: Option<(std::sync::Arc<MutationQueue>, String)>,
    review: Option<std::sync::Arc<crate::decisions::Approval>>,
    _commit_guard: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl FileApproval {
    // Keep the previous inode intact until publication. Advisory locks alone
    // cannot protect a file against an editor that saves through rename.
    async fn publish(
        path: &Path,
        expected: &FileRevision,
        change: Option<(&[u8], bool)>,
        restore_mode: Option<u32>,
        approval: Option<&Self>,
    ) -> std::io::Result<()> {
        use std::io::Error;
        if file_revision(path).await? != *expected {
            return Err(Error::other("file changed during approval"));
        }
        let recheck = || -> std::io::Result<()> {
            if let Some(review) = approval.and_then(|a| a.review.as_ref()) {
                review.recheck().map_err(Error::other)?;
            }
            Ok(())
        };
        // Register the installed revision before any fallible retention work.
        // A later failure must still participate in guarded patch rollback.
        let installed = |revision| -> std::io::Result<()> {
            if let Some((queue, id)) = approval.and_then(|a| a.checkpoint.as_ref()) {
                queue.record_post(id, path, revision)?;
            }
            Ok(())
        };
        let retain = async |displaced: &Path| -> std::io::Result<()> {
            if let Some((queue, id)) = approval.and_then(|a| a.checkpoint.as_ref()) {
                let target = queue.displaced_path(id, path).map_err(Error::other)?;
                // The immutable .bak is the undo source. This independent
                // name preserves late writes via a previously opened handle.
                if let Err(error) = tokio::fs::hard_link(displaced, &target).await
                    && !matches!(
                        error.kind(),
                        std::io::ErrorKind::CrossesDevices | std::io::ErrorKind::Unsupported
                    )
                {
                    return Err(error);
                }
            }
            Ok(())
        };
        let original = quarantine_target(path, "review", 0)
            .await
            .map_err(Error::other)?;
        let dir = original
            .parent()
            .ok_or_else(|| Error::other("missing staging directory"))?;
        let next = dir.join("next");
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let mut displaced = false;
        let result = async {
            let existing = *expected != FileRevision::Missing;
            let _lock = if existing {
                let meta = tokio::fs::symlink_metadata(path).await?;
                if !meta.is_file() {
                    return Err(Error::other("review target is no longer a regular file"));
                }
                let mut options = tokio::fs::OpenOptions::new();
                options.read(true).write(true);
                // An exclusive Windows byte lock also denies our own append
                // and fingerprint reads through separate handles. Exclude
                // writable opens while permitting reads and the rename below.
                #[cfg(windows)]
                {
                    use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
                    options.share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0);
                }
                let file = options.open(path).await?.into_std().await;
                #[cfg(not(windows))]
                file.try_lock().map_err(Error::from)?;
                Some(file)
            } else {
                None
            };
            let mut intended = FileRevision::Missing;
            if let Some((data, append)) = change {
                let mut hasher = Sha256::new();
                let mut size = data.len() as u64;
                #[cfg(windows)]
                let mut file = if let Some(original) = &_lock {
                    let source = original.try_clone()?;
                    let dest = next.clone();
                    let file = tokio::task::spawn_blocking(move || {
                        private_dir::replacement(&dest, &source)
                    })
                    .await??;
                    tokio::fs::File::from_std(file)
                } else {
                    tokio::fs::File::create_new(&next).await?
                };
                #[cfg(not(windows))]
                let mut file = tokio::fs::File::create_new(&next).await?;
                if existing {
                    if append {
                        let bytes = tokio::fs::read(path).await?;
                        if revision_from_bytes(&bytes) != *expected {
                            return Err(Error::other("file changed during append"));
                        }
                        hasher.update(&bytes);
                        size += bytes.len() as u64;
                        file.write_all(&bytes).await?;
                    }
                    let permissions = tokio::fs::metadata(path).await?.permissions();
                    #[cfg(unix)]
                    let permissions = {
                        use std::os::unix::fs::PermissionsExt as _;
                        std::fs::Permissions::from_mode(permissions.mode() & 0o777)
                    };
                    file.set_permissions(permissions).await?;
                }
                hasher.update(data);
                intended = FileRevision::Present {
                    bytes: size,
                    fingerprint: hasher.finalize().into(),
                };
                file.write_all(data).await?;
                // Tokio can defer the final write error until flush. Never
                // publish a short staging file when a quota is exhausted.
                file.flush().await?;
                if let Some(mode) = restore_mode {
                    set_mode(&next, mode & 0o777).await.map_err(Error::other)?;
                }
                file.sync_all().await?;
                drop(file);
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if existing {
                    if file_revision(&next).await? != intended {
                        return Err(Error::other("staged file changed during approval"));
                    }
                    recheck()?;
                    exchange_files(path, &next)?;
                    displaced = true;
                    if !tokio::fs::symlink_metadata(&next).await?.is_file()
                        || file_revision(&next).await? != *expected
                    {
                        if file_revision(path).await? == intended {
                            exchange_files(path, &next)?;
                            displaced = file_revision(&next).await? != intended;
                        }
                        return Err(Error::other("file changed during publication"));
                    }
                    installed(intended)?;
                    retain(&next).await?;
                    return Ok(());
                }
            }
            if existing {
                // Check no-clobber publication support before moving the target.
                let probe = dir.join("probe");
                tokio::fs::hard_link(path, &probe).await?;
                tokio::fs::remove_file(probe).await?;
                recheck()?;
                tokio::fs::rename(path, &original).await?;
                if !tokio::fs::symlink_metadata(&original).await?.is_file()
                    || file_revision(&original).await? != *expected
                {
                    return Err(Error::other("file changed during approval"));
                }
            }
            // A third-party save after the rename must win. Never overwrite it.
            if change.is_some() {
                recheck()?;
                tokio::fs::hard_link(&next, path).await?;
                installed(intended)?;
            }
            if existing {
                if file_revision(&original).await? != *expected {
                    return Err(Error::other("the original changed during publication"));
                }
                retain(&original).await?;
                tokio::fs::remove_file(&original).await?;
                if change.is_none() {
                    installed(FileRevision::Missing)?;
                }
            }
            Ok(())
        }
        .await;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if result.is_err() && displaced {
            return Err(Error::other(format!(
                "Concurrent change. Displaced version retained at {}",
                next.display()
            )));
        }
        let _ = tokio::fs::remove_file(&next).await;
        if result.is_err() && tokio::fs::symlink_metadata(&original).await.is_ok() {
            if tokio::fs::hard_link(&original, path).await.is_err() {
                return Err(Error::other(format!(
                    "Concurrent file change. Original retained at {}",
                    original.display()
                )));
            }
            let _ = tokio::fs::remove_file(&original).await;
        }
        let _ = tokio::fs::remove_dir(dir).await;
        result
    }

    pub(super) async fn write(
        &self,
        path: &Path,
        data: &[u8],
        append: bool,
    ) -> std::io::Result<()> {
        if let Some(revisions) = &self.revisions {
            let result = match revisions.get(path) {
                Some(expected) => {
                    Self::publish(path, expected, Some((data, append)), None, Some(self)).await
                }
                None => Err(std::io::Error::other("target was not reviewed")),
            };
            if let Err(error) = result {
                return match self.abort().await {
                    Ok(()) => Err(error),
                    Err(rollback) => Err(std::io::Error::other(format!(
                        "{error}. Rollback also failed: {rollback}"
                    ))),
                };
            }
            return Ok(());
        }
        if !append {
            return tokio::fs::write(path, data).await;
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?;
        file.write_all(data).await?;
        file.flush().await
    }

    pub(super) async fn remove(&self, path: &Path) -> std::io::Result<()> {
        let Some(revisions) = &self.revisions else {
            return tokio::fs::remove_file(path).await;
        };
        let expected = revisions
            .get(path)
            .ok_or_else(|| std::io::Error::other("target was not reviewed"))?;
        Self::publish(path, expected, None, None, Some(self)).await?;
        Ok(())
    }

    /// Mark a checkpoint usable only after the whole tool operation commits.
    pub(super) async fn finish(&self) -> std::io::Result<()> {
        let Some((queue, id)) = &self.checkpoint else {
            return Ok(());
        };
        queue.finish_checkpoint(id).await
    }

    pub(super) async fn abort(&self) -> Result<(), String> {
        match &self.checkpoint {
            Some((queue, id)) => queue.abort_checkpoint(id).await,
            None => Ok(()),
        }
    }
}

/// Bind approvals to every resolved target, including additions, deletions
/// and both sides of a rename. No arguments or file contents are persisted.
pub(super) async fn require_file_approval(
    ctx: &ToolContext,
    kind: MutationKind,
    tool_name: &str,
    summary: String,
    arguments: &Value,
    paths: &[PathBuf],
) -> Result<FileApproval, ToolOutput> {
    if ctx.mutations.policy == MutationPolicy::Execute {
        return Ok(FileApproval {
            revisions: None,
            checkpoint: None,
            review: None,
            _commit_guard: None,
        });
    }
    let Some(queue) = ctx.mutations.queue.as_ref() else {
        return Err(ToolOutput::error(
            "mutation queue is required by tool context",
        ));
    };
    if let Some(id) = &ctx.mutations.approved_id {
        let expected = queue.lock().file_revisions.get(id).cloned();
        let Some(expected) = expected else {
            queue.take_approval(id);
            return Err(ToolOutput::error("mutation approval was not granted"));
        };
        if expected.len() != paths.len() || paths.iter().any(|path| !expected.contains_key(path)) {
            queue.take_approval(id);
            return Err(ToolOutput::error(
                "The resolved mutation targets changed. No change was applied.",
            ));
        }
        for path in paths {
            if let Some(error) = revalidate_approved_file(ctx, path, &ctx.display(path)).await {
                return Err(error);
            }
        }
        let guard = queue.commit_gate.clone().lock_owned().await;
        for path in paths {
            match file_revision(path).await {
                Ok(current) if expected.get(path) == Some(&current) => {}
                Ok(_) => {
                    return Err(ToolOutput::error(format!(
                        "{} changed after review was requested. No change was applied.",
                        ctx.display(path)
                    )));
                }
                Err(error) => {
                    return Err(ToolOutput::error(format!(
                        "Cannot check {} before mutation approval: {error}",
                        ctx.display(path)
                    )));
                }
            }
        }
        if let Some(error) = require_approval(ctx, kind, tool_name, summary, arguments) {
            return Err(error);
        }
        let checkpoint = queue
            .begin_checkpoint(
                id,
                ctx.mutations.review.as_ref().map(|r| r.changeset_id()),
                &expected,
            )
            .await
            .map_err(|error| {
                ToolOutput::error(format!(
                    "Cannot create local checkpoint before mutation: {error}"
                ))
            })?;
        return Ok(FileApproval {
            revisions: Some(expected),
            checkpoint: checkpoint.then(|| (std::sync::Arc::clone(queue), id.clone())),
            review: ctx.mutations.review.clone(),
            _commit_guard: Some(guard),
        });
    }
    let mut revisions = BTreeMap::new();
    for path in paths {
        match file_revision(path).await {
            Ok(revision) => {
                revisions.insert(path.clone(), revision);
            }
            Err(error) => {
                return Err(ToolOutput::error(format!(
                    "Cannot check {} before mutation approval: {error}",
                    ctx.display(path)
                )));
            }
        }
    }
    Err(enqueue(
        ctx, queue, kind, tool_name, summary, arguments, revisions,
    ))
}

pub(crate) async fn revalidate_approved_file(
    ctx: &ToolContext,
    path: &Path,
    shown: &str,
) -> Option<ToolOutput> {
    let id = ctx.mutations.approved_id.as_ref()?;
    let queue = ctx.mutations.queue.as_ref()?;
    let expected = queue
        .lock()
        .file_revisions
        .get(id)
        .and_then(|files| files.get(path))
        .cloned();
    let message = match (expected, file_revision(path).await) {
        (Some(expected), Ok(current)) if expected == current => return None,
        (_, Err(error)) => format!("Cannot check {shown} before mutation approval: {error}"),
        _ => format!("{shown} changed after review was requested. No change was applied."),
    };
    queue.take_approval(id);
    Some(ToolOutput::error(message).with_details(json!({
        "status":"conflict","mutation_id":id,"path":shown,
    })))
}

impl ToolContext {
    /// Apply the same session binding and host checks to native extension
    /// commands as to built-in tools, without exposing the permit itself.
    pub fn require_command_approval(
        &self,
        tool: &str,
        summary: String,
        arguments: &Value,
    ) -> Option<ToolOutput> {
        require_approval(self, MutationKind::Command, tool, summary, arguments)
    }
}

/// Gate a mutation. Returns `None` when the tool may proceed, otherwise the
/// result to hand back to the model (queued for approval, or refused).
pub(crate) fn require_approval(
    ctx: &ToolContext,
    kind: MutationKind,
    tool_name: &str,
    summary: String,
    arguments: &Value,
) -> Option<ToolOutput> {
    if ctx.mutations.policy == MutationPolicy::Execute {
        return None;
    }
    let Some(queue) = ctx.mutations.queue.as_ref() else {
        return Some(ToolOutput::error(
            "mutation queue is required by tool context",
        ));
    };
    if let Some(id) = &ctx.mutations.approved_id {
        if queue.session(id).is_some()
            && ctx.mutations.review.is_none()
            && queue.approved(id).is_some_and(|m| m.call_id.is_some())
        {
            return Some(ToolOutput::error("A session approval permit is required"));
        }
        if let Some(approval) = &ctx.mutations.review
            && let Err(error) = approval.commit(id, tool_name, kind)
        {
            queue.take_approval(id);
            return Some(ToolOutput::error(format!("Approval expired: {error:#}")));
        }
        if queue.take_approval(id) {
            return None;
        }
        return Some(
            ToolOutput::error("mutation approval was not granted").with_details(json!({
                "status": "permission_denied",
                "mutation_id": id,
            })),
        );
    }
    Some(enqueue(
        ctx,
        queue,
        kind,
        tool_name,
        summary,
        arguments,
        BTreeMap::new(),
    ))
}

fn enqueue(
    ctx: &ToolContext,
    queue: &MutationQueue,
    kind: MutationKind,
    tool_name: &str,
    summary: String,
    arguments: &Value,
    revisions: BTreeMap<PathBuf, FileRevision>,
) -> ToolOutput {
    let id = queue.enqueue_checked(
        PendingMutation {
            id: String::new(),
            kind,
            tool_name: tool_name.to_string(),
            call_id: ctx.call_id.clone(),
            summary: summary.clone(),
            arguments: arguments.clone(),
        },
        revisions,
        ctx.session_id.as_deref(),
    );
    ToolOutput::error(format!(
            "Pending approval: {summary}. The change was not applied; it is queued as {id} until the user approves it."
        ))
        .with_details(json!({
            "status": "pending_approval",
            "mutation_id": id,
            "queued": true,
            "kind": kind.as_str(),
            "tool_name": tool_name,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(summary: &str) -> PendingMutation {
        PendingMutation {
            id: String::new(),
            kind: MutationKind::FileWrite,
            tool_name: "write".into(),
            call_id: None,
            summary: summary.into(),
            arguments: json!({}),
        }
    }

    #[tokio::test]
    async fn commit_refuses_changes_after_the_approval_gate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft");
        let approval = |revision| FileApproval {
            revisions: Some(BTreeMap::from([(path.clone(), revision)])),
            checkpoint: None,
            review: None,
            _commit_guard: None,
        };
        let new = approval(FileRevision::Missing);
        std::fs::write(&path, "mine").unwrap();
        assert!(new.write(&path, b"replace", false).await.is_err());
        let checked = approval(file_revision(&path).await.unwrap());
        std::fs::write(&path, "edit").unwrap();
        assert!(checked.write(&path, b"replace", false).await.is_err());
        assert!(checked.remove(&path).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edit");
        let current = approval(file_revision(&path).await.unwrap());
        current.write(&path, b"ed", false).await.unwrap();
        let current = approval(file_revision(&path).await.unwrap());
        current.write(&path, b"it", true).await.unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edit");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn reviewed_append_excludes_open_writers_and_rechecks_after_rename() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("draft");
        std::fs::write(&path, "first").unwrap();
        let approval = FileApproval {
            revisions: Some(BTreeMap::from([(
                path.clone(),
                file_revision(&path).await.unwrap(),
            )])),
            checkpoint: None,
            review: None,
            _commit_guard: None,
        };
        let writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        approval.write(&path, b" second", true).await.unwrap_err();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        drop(writer);
        approval.write(&path, b" second", true).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first second");
        assert_eq!(std::fs::read_dir(project.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn approval_does_not_truncate_an_external_writers_open_file() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("draft");
        std::fs::write(&path, "first").unwrap();
        let mut writer = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let approval = FileApproval {
            revisions: Some(BTreeMap::from([(
                path.clone(),
                file_revision(&path).await.unwrap(),
            )])),
            checkpoint: None,
            review: None,
            _commit_guard: None,
        };
        approval.write(&path, b"reviewed", false).await.unwrap();
        let mut original = String::new();
        std::io::Read::read_to_string(&mut writer, &mut original).unwrap();
        assert_eq!(original, "first");
        std::io::Write::write_all(&mut writer, b" external").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "reviewed");
        assert_eq!(std::fs::read_dir(project.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn checkpoint_preserves_writes_to_the_displaced_inode() {
        for before_finish in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("scene.md");
            std::fs::write(&path, "draft").unwrap();
            let mut writer = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            let queue = std::sync::Arc::new(MutationQueue::new());
            queue.set_checkpoint_root(root.path().join("checkpoints"));
            let id = "review";
            let revisions = BTreeMap::from([(path.clone(), file_revision(&path).await.unwrap())]);
            queue.begin_checkpoint(id, None, &revisions).await.unwrap();
            let approval = FileApproval {
                revisions: Some(revisions),
                checkpoint: Some((queue.clone(), id.into())),
                review: None,
                _commit_guard: None,
            };
            approval.write(&path, b"approved", false).await.unwrap();
            if !before_finish {
                approval.finish().await.unwrap();
            }
            std::io::Write::write_all(&mut writer, b" external").unwrap();
            if before_finish {
                assert!(
                    approval
                        .finish()
                        .await
                        .unwrap_err()
                        .to_string()
                        .contains("External edits")
                );
            } else {
                assert!(queue.verify_applied(id).await.is_err());
                assert!(queue.undo(id).await.is_err());
            }
            assert_eq!(
                std::fs::read_to_string(queue.displaced_path(id, &path).unwrap()).unwrap(),
                "draft external"
            );
            assert_eq!(std::fs::read_to_string(path).unwrap(), "approved");
        }
    }

    #[tokio::test]
    async fn checkpoint_undo_refuses_later_changes_and_restores_original() {
        let project = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let path = project.path().join("draft");
        std::fs::write(&path, "before").unwrap();
        let queue = std::sync::Arc::new(MutationQueue::new());
        queue.set_checkpoint_root(store.path().to_path_buf());
        let id = "mutation-1";
        let revisions = BTreeMap::from([(path.clone(), file_revision(&path).await.unwrap())]);
        assert!(queue.begin_checkpoint(id, None, &revisions).await.unwrap());
        let approval = FileApproval {
            revisions: Some(revisions),
            checkpoint: Some((queue.clone(), id.into())),
            review: None,
            _commit_guard: None,
        };
        approval.write(&path, b"after", false).await.unwrap();
        approval.finish().await.unwrap();
        assert!(queue.can_undo(id));
        queue.verify_applied(id).await.unwrap();
        std::fs::write(&path, "other").unwrap();
        assert!(
            queue
                .undo(id)
                .await
                .unwrap_err()
                .contains("changed after commit")
        );
        std::fs::write(&path, "after").unwrap();
        queue.undo(id).await.unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
    }

    #[tokio::test]
    async fn checkpoint_undo_restores_an_approved_deletion() {
        let project = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let path = project.path().join("deleted");
        std::fs::write(&path, "before").unwrap();
        let queue = std::sync::Arc::new(MutationQueue::new());
        queue.set_checkpoint_root(store.path().to_path_buf());
        let id = "mutation-delete";
        let revisions = BTreeMap::from([(path.clone(), file_revision(&path).await.unwrap())]);
        queue.begin_checkpoint(id, None, &revisions).await.unwrap();
        let approval = FileApproval {
            revisions: Some(revisions),
            checkpoint: Some((queue.clone(), id.into())),
            review: None,
            _commit_guard: None,
        };
        approval.remove(&path).await.unwrap();
        approval.finish().await.unwrap();
        assert!(!path.exists());
        queue.undo(id).await.unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
    }

    #[tokio::test]
    async fn abort_restores_the_applied_prefix_of_a_multi_file_change() {
        let project = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let first = project.path().join("first");
        let second = project.path().join("second");
        std::fs::write(&first, "one").unwrap();
        std::fs::write(&second, "two").unwrap();
        let queue = std::sync::Arc::new(MutationQueue::new());
        queue.set_checkpoint_root(store.path().to_path_buf());
        let id = "mutation-partial";
        let revisions = BTreeMap::from([
            (first.clone(), file_revision(&first).await.unwrap()),
            (second.clone(), file_revision(&second).await.unwrap()),
        ]);
        queue.begin_checkpoint(id, None, &revisions).await.unwrap();
        let approval = FileApproval {
            revisions: Some(revisions),
            checkpoint: Some((queue.clone(), id.into())),
            review: None,
            _commit_guard: None,
        };
        approval.write(&first, b"changed", false).await.unwrap();
        // Simulate a later patch target failing before it is applied.
        approval.abort().await.unwrap();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
    }

    #[tokio::test]
    async fn retention_failure_after_publish_still_rolls_back_the_append() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("draft");
        std::fs::write(&path, "before").unwrap();
        let queue = std::sync::Arc::new(MutationQueue::new());
        queue.set_checkpoint_root(project.path().join("checkpoints"));
        let id = "retain";
        let revisions = BTreeMap::from([(path.clone(), file_revision(&path).await.unwrap())]);
        queue.begin_checkpoint(id, None, &revisions).await.unwrap();
        let reserved = queue.displaced_path(id, &path).unwrap();
        std::fs::write(&reserved, "unrelated").unwrap();
        let approval = FileApproval {
            revisions: Some(revisions),
            checkpoint: Some((queue.clone(), id.into())),
            review: None,
            _commit_guard: None,
        };
        approval.write(&path, b" after", true).await.unwrap_err();
        // Standalone write, append and edit callers return immediately on
        // error. The shared write path must have rolled back already.
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        assert_eq!(std::fs::read(&reserved).unwrap(), b"unrelated");
        assert!(!queue.can_undo(id));
    }

    #[tokio::test]
    async fn partial_rollback_preserves_external_save_and_recovers_other_targets() {
        let project = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let first = project.path().join("first");
        let second = project.path().join("second");
        std::fs::write(&first, "one").unwrap();
        std::fs::write(&second, "two").unwrap();
        let queue = std::sync::Arc::new(MutationQueue::new());
        queue.set_checkpoint_root(store.path().to_path_buf());
        let id = "mutation-interrupted";
        let revisions = BTreeMap::from([
            (first.clone(), file_revision(&first).await.unwrap()),
            (second.clone(), file_revision(&second).await.unwrap()),
        ]);
        queue.begin_checkpoint(id, None, &revisions).await.unwrap();
        let dir = store.path().join(id);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for (path, expected) in [
                (store.path().to_owned(), 0o700),
                (dir.clone(), 0o700),
                (dir.join("manifest.json"), 0o600),
                (dir.join("0.bak"), 0o600),
                (dir.join("1.bak"), 0o600),
            ] {
                assert_eq!(
                    path.metadata().unwrap().permissions().mode() & 0o777,
                    expected
                );
            }
        }
        let approval = FileApproval {
            revisions: Some(revisions),
            checkpoint: Some((queue.clone(), id.into())),
            review: None,
            _commit_guard: None,
        };
        approval
            .write(&first, b"first change", false)
            .await
            .unwrap();
        approval
            .write(&second, b"second change", false)
            .await
            .unwrap();
        std::fs::write(&first, "external save").unwrap();
        let message = approval.abort().await.unwrap_err();
        assert!(message.contains("partially applied"));
        assert!(message.contains(&dir.display().to_string()));
        assert_eq!(std::fs::read(&first).unwrap(), b"external save");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        assert_eq!(std::fs::read(dir.join("0.bak")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.join("1.bak")).unwrap(), b"two");
        assert!(!queue.can_undo(id));
    }

    #[test]
    fn queue_assigns_ids_and_approves_or_rejects() {
        let queue = MutationQueue::new();
        let a = queue.enqueue(pending("a"));
        let b = queue.enqueue(pending("b"));
        assert_eq!((a.as_str(), b.as_str()), ("mutation-1", "mutation-2"));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.approve(&a).unwrap().summary, "a");
        assert!(queue.is_approved(&a));
        assert!(queue.approve(&a).is_none());
        assert!(queue.reject(&b));
        assert!(!queue.reject(&b));
        assert!(queue.is_empty());
        assert!(queue.take_approval(&a));
        assert!(!queue.take_approval(&a));
    }
}
