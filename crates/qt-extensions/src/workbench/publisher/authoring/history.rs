//! Private, content-addressed script history for one Publisher episode.
use super::{Binding, Book, Context, Manager, Result, Script, digest, ensure, local_media, read};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 900_000;
const MAX_LINKS: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScriptSnapshot {
    pub version: u64,
    pub script: Script,
    pub sources: BTreeMap<String, String>,
    pub previous_script: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    scope: String,
    snapshot: ScriptSnapshot,
}

fn scope(file: &Path) -> Result<String> {
    let name = file.to_str().context("Invalid episode storage path")?;
    Ok(digest(name.as_bytes()))
}

fn directory(file: &Path) -> PathBuf {
    file.with_extension("script-history")
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn checked_directory(file: &Path, create: bool) -> Result<PathBuf> {
    let dir = directory(file);
    if create {
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&dir)
        };
        #[cfg(windows)]
        let created = qt_core::tools::create_private_directory(&dir);
        #[cfg(not(any(unix, windows)))]
        let created = fs::create_dir(&dir);
        match created {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    let meta = fs::symlink_metadata(&dir).context("Script history unavailable")?;
    ensure!(
        meta.is_dir() && !meta.file_type().is_symlink(),
        "Invalid script history directory"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Invalid script history directory"
        );
    }
    Ok(dir)
}

fn bytes(file: &Path, snapshot: &ScriptSnapshot) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(&Stored {
        scope: scope(file)?,
        snapshot: snapshot.clone(),
    })?;
    ensure!(bytes.len() as u64 <= LIMIT, "Script snapshot too large");
    Ok(bytes)
}

fn load(file: &Path, hash: &str) -> Result<ScriptSnapshot> {
    ensure!(valid_hash(hash), "Invalid script history reference");
    let dir = checked_directory(file, false)?;
    let mut bytes = Vec::new();
    local_media::open_source(&dir, &format!("{hash}.json"))?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT && digest(&bytes) == hash,
        "Script snapshot damaged"
    );
    let stored: Stored = serde_json::from_slice(&bytes).context("Invalid script snapshot")?;
    ensure!(
        stored.scope == scope(file)?,
        "Script snapshot belongs to another episode"
    );
    if let Some(previous) = &stored.snapshot.previous_script {
        ensure!(valid_hash(previous), "Invalid script history reference");
    }
    Ok(stored.snapshot)
}

/// Called under the exclusive episode lease before replacing the book.
pub(super) fn remember(file: &Path, current: &Book, next: &mut Book) -> Result<()> {
    next.previous_script.clone_from(&current.previous_script);
    if current.script.beats.is_empty()
        || (current.script == next.script && current.sources == next.sources)
    {
        return Ok(());
    }
    let snapshot = ScriptSnapshot {
        version: current.version,
        script: current.script.clone(),
        sources: current.sources.clone(),
        previous_script: current.previous_script.clone(),
    };
    let bytes = bytes(file, &snapshot)?;
    let hash = digest(&bytes);
    let dir = checked_directory(file, true)?;
    let destination = dir.join(format!("{hash}.json"));
    let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    match stage.persist_noclobber(&destination) {
        Ok(_) => {}
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            ensure!(load(file, &hash)? == snapshot, "Script snapshot damaged");
        }
        Err(e) => return Err(e.error.into()),
    }
    #[cfg(unix)]
    fs::File::open(&dir)?.sync_all()?;
    next.previous_script = Some(hash);
    Ok(())
}

impl Binding {
    /// Browse one predecessor at a time. A supplied snapshot must be reachable
    /// from the current saved book in this episode's private history.
    pub fn previous_script(
        &self,
        m: &Manager,
        root: &Path,
        book: &Book,
        previous: Option<&ScriptSnapshot>,
    ) -> Result<ScriptSnapshot> {
        let _locks = self.lease(m, root, true)?;
        let file = self.file(m)?.with_extension("authoring.json");
        let current: Book = read(&file)?;
        ensure!(
            serde_json::to_vec(&current)? == serde_json::to_vec(book)?,
            "Episode changed. Reload script history."
        );
        let target = previous
            .map(|p| bytes(&file, p).map(|b| digest(&b)))
            .transpose()?;
        let mut link = current
            .previous_script
            .clone()
            .context("No earlier script")?;
        let mut newer_version = current.version;
        for _ in 0..MAX_LINKS {
            let snapshot = load(&file, &link)?;
            ensure!(
                snapshot.version < newer_version,
                "Invalid script history order"
            );
            if target.as_ref().is_none_or(|target| *target == link) {
                if previous.is_none() {
                    return Ok(snapshot);
                }
                let older = snapshot.previous_script.context("No earlier script")?;
                let predecessor = load(&file, &older)?;
                ensure!(
                    predecessor.version < snapshot.version,
                    "Invalid script history order"
                );
                return Ok(predecessor);
            }
            newer_version = snapshot.version;
            link = snapshot
                .previous_script
                .context("Snapshot is not in this episode's history")?;
        }
        anyhow::bail!("Script history exceeds the browsing limit")
    }
}
