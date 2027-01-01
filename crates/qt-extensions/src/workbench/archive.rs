//! The verified `.wspkg` archive boundary.
//!
//! Archives are authenticated before extraction, extracted only into a sibling
//! staging directory, and published with one rename.  `Package` deliberately
//! keeps a digest inventory: files are checked again when a consumer reads
//! them, so a package is not trusted merely because it was once installed.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use tempfile::Builder;
use zip::{CompressionMethod, ZipArchive};

use super::manifest::Manifest;

const PACKAGE_MANIFEST: &str = "plugin.toml";
const ARCHIVE_FILE: &str = ".package.wspkg";
const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 4_096;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EXPANDED_BYTES: u64 = 128 * 1024 * 1024;

/// The host's authentication decision for archive bytes.
#[derive(Debug, Clone)]
pub enum ArchiveTrust {
    /// The SHA-256 digest previously obtained from a trusted channel.
    Digest([u8; 32]),
    /// A detached Ed25519 signature over the complete archive bytes.
    PublisherSignature {
        publisher: Box<VerifyingKey>,
        signature: Signature,
    },
}

#[derive(Debug, Clone)]
struct InventoryEntry {
    path: String,
    sha256: String,
    bytes: u64,
}

/// An installed package whose content is rechecked on every read.
#[derive(Debug, Clone)]
pub struct Package {
    root: PathBuf,
    manifest: Manifest,
    digest: [u8; 32],
    files: BTreeMap<String, InventoryEntry>,
}

impl Package {
    /// Parse the manifest from a bounded, stored archive without extracting or
    /// authenticating it.  This is for a host's pre-install UI only.
    pub fn inspect(archive_bytes: &[u8]) -> Result<Manifest> {
        let contents = archive_contents(archive_bytes)?;
        let manifest = contents
            .get(PACKAGE_MANIFEST)
            .ok_or_else(|| anyhow!("archive does not contain {PACKAGE_MANIFEST}"))?;
        let manifest =
            Manifest::parse(std::str::from_utf8(manifest).context("plugin.toml is not UTF-8")?)?;
        verify_references(&manifest, &contents)?;
        Ok(manifest)
    }

    /// Authenticate, stage and atomically publish an archive at the exact
    /// absolute destination selected by the host.  The destination must not
    /// already exist: installed versions are never overwritten in place.
    pub fn install(destination: &Path, archive_bytes: &[u8], trust: ArchiveTrust) -> Result<Self> {
        ensure!(
            destination.is_absolute(),
            "package destination must be absolute"
        );
        ensure!(!destination.exists(), "package destination already exists");
        let digest = verify_archive(archive_bytes, &trust)?;

        let contents = archive_contents(archive_bytes)?;
        let manifest_bytes = contents
            .get(PACKAGE_MANIFEST)
            .ok_or_else(|| anyhow!("archive does not contain {PACKAGE_MANIFEST}"))?;
        let manifest = Manifest::parse(
            std::str::from_utf8(manifest_bytes).context("plugin.toml is not UTF-8")?,
        )?;
        verify_references(&manifest, &contents)?;

        let parent = destination
            .parent()
            .ok_or_else(|| anyhow!("package destination has no parent"))?;
        fs::create_dir_all(parent).context("creating package destination parent")?;
        let stage = Builder::new().prefix(".qt-package-").tempdir_in(parent)?;
        let stage_path = stage.path();
        let inventory = write_staged(stage_path, &contents, archive_bytes)?;
        // Re-open staged files before publication; never publish what we did
        // not hash from disk.
        let staged_digest: [u8; 32] = Sha256::digest(read_bounded(
            &stage_path.join(ARCHIVE_FILE),
            MAX_ARCHIVE_BYTES as u64,
        )?)
        .into();
        ensure!(staged_digest == digest, "staged archive digest changed");
        for entry in inventory.values() {
            verify_file(stage_path, entry)?;
        }
        make_read_only(stage_path, &inventory)?;
        ensure_no_symlink_ancestors(stage_path, &inventory)?;
        #[cfg(not(windows))]
        {
            sync_retained_archive(stage_path)?;
            sync_package_tree(stage_path, &inventory)?;
            sync_directory(parent)?;
        }
        publish_no_replace(stage_path, destination)?;
        // Recheck the retained tree. Unix also flushes directory entries.
        // Windows uses synchronized file writes and a write-through move.
        ensure_no_symlink_ancestors(destination, &inventory)?;
        #[cfg(not(windows))]
        {
            sync_retained_archive(destination)?;
            sync_package_tree(destination, &inventory)?;
            sync_directory(parent)?;
        }
        // `TempDir` now names a path which no longer exists, so its drop is a no-op.
        drop(stage);
        Self::open(destination, digest)
    }

    /// Reauthenticate an installed package against the caller's pinned digest,
    /// then verify each extracted file against the authenticated archive.
    pub fn open(root: &Path, expected_digest: [u8; 32]) -> Result<Self> {
        ensure!(root.is_absolute(), "package root must be absolute");
        let archive = read_bounded(&root.join(ARCHIVE_FILE), MAX_ARCHIVE_BYTES as u64)?;
        let digest: [u8; 32] = Sha256::digest(&archive).into();
        ensure!(
            digest == expected_digest,
            "installed archive digest does not match pinned digest"
        );
        let contents = archive_contents(&archive)?;
        let manifest_bytes = contents
            .get(PACKAGE_MANIFEST)
            .ok_or_else(|| anyhow!("archive does not contain {PACKAGE_MANIFEST}"))?;
        let manifest = Manifest::parse(
            std::str::from_utf8(manifest_bytes).context("installed plugin.toml is not UTF-8")?,
        )?;
        verify_references(&manifest, &contents)?;
        let mut files = BTreeMap::new();
        for (path, bytes) in contents {
            let entry = InventoryEntry {
                path: path.clone(),
                sha256: hex_digest(&bytes),
                bytes: bytes.len() as u64,
            };
            ensure!(
                files.insert(path, entry).is_none(),
                "duplicate archive entry"
            );
        }
        for entry in files.values() {
            verify_file(root, entry)?;
        }

        Ok(Self {
            root: root.to_path_buf(),
            manifest,
            digest,
            files,
        })
    }

    pub(super) fn assets(&self) -> Result<BTreeMap<String, String>> {
        self.manifest
            .assets
            .iter()
            .map(|(name, path)| Ok((name.clone(), String::from_utf8(self.read(path)?)?)))
            .collect()
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// Read an archived package file after revalidating its stored digest.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let path = normalize_relative(path)?;
        let entry = self
            .files
            .get(&path)
            .ok_or_else(|| anyhow!("file is not in package inventory: {path}"))?;
        verify_file(&self.root, entry)
    }
}

fn verify_archive(bytes: &[u8], trust: &ArchiveTrust) -> Result<[u8; 32]> {
    ensure!(
        bytes.len() <= MAX_ARCHIVE_BYTES,
        "archive exceeds size limit"
    );
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    match trust {
        ArchiveTrust::Digest(expected) => ensure!(
            &digest == expected,
            "archive digest does not match trusted digest"
        ),
        ArchiveTrust::PublisherSignature {
            publisher,
            signature,
        } => publisher
            .verify(bytes, signature)
            .map_err(|_| anyhow!("archive signature is not trusted"))?,
    }
    Ok(digest)
}

fn archive_contents(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    ensure!(
        bytes.len() <= MAX_ARCHIVE_BYTES,
        "archive exceeds size limit"
    );
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("invalid ZIP archive")?;
    ensure!(zip.len() <= MAX_ENTRIES, "archive has too many entries");
    let mut raw = Vec::new();
    let mut contents = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut total = 0_u64;
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        ensure!(
            entry.compression() == CompressionMethod::Stored,
            "compressed ZIP entries are not allowed"
        );
        let name = entry.name().to_owned();
        let path = normalize_relative(&name)?;
        ensure!(
            path == name.trim_end_matches('/'),
            "archive entry has a non-canonical path"
        );
        ensure!(
            entry.unix_mode().is_none_or(|m| m & 0o170000 != 0o120000),
            "archive symlinks are not allowed"
        );
        let case_key = path.to_lowercase();
        ensure!(
            seen.insert(case_key),
            "archive has duplicate or case-aliased entries"
        );
        if entry.is_dir() {
            continue;
        }
        let declared_size = entry.size();
        ensure!(
            declared_size <= MAX_FILE_BYTES,
            "archive entry exceeds file size limit"
        );
        total = total
            .checked_add(declared_size)
            .ok_or_else(|| anyhow!("archive size overflow"))?;
        ensure!(
            total <= MAX_EXPANDED_BYTES,
            "archive exceeds expanded size limit"
        );
        raw.clear();
        entry.take(MAX_FILE_BYTES + 1).read_to_end(&mut raw)?;
        ensure!(
            raw.len() as u64 == declared_size,
            "malformed archive entry length"
        );
        ensure!(
            contents.insert(path, std::mem::take(&mut raw)).is_none(),
            "duplicate archive entry"
        );
    }
    ensure!(
        !contents.contains_key(ARCHIVE_FILE),
        "archive uses reserved package filename"
    );
    let files: HashSet<_> = contents.keys().map(|p| p.to_ascii_lowercase()).collect();
    for path in &files {
        for (i, _) in path.match_indices('/') {
            ensure!(
                !files.contains(&path[..i]),
                "archive has an ambiguous file/directory target"
            );
        }
    }
    ensure!(
        contents.contains_key(PACKAGE_MANIFEST),
        "archive must be rooted at plugin.toml"
    );
    Ok(contents)
}

fn normalize_relative(raw: &str) -> Result<String> {
    ensure!(
        !raw.is_empty() && raw.is_ascii(),
        "package paths must be non-empty ASCII"
    );
    ensure!(!raw.contains('\\'), "package paths must use '/' separators");
    ensure!(!raw.contains(':'), "package paths must not contain ':'");
    let name = raw.strip_suffix('/').unwrap_or(raw);
    ensure!(
        name.len() <= 512 && name.split('/').count() <= 32,
        "package path too deep or long"
    );
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
                && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.len() == 4
                    && stem.as_bytes()[3].is_ascii_digit()),
            "invalid portable package path"
        );
    }
    ensure!(
        !name
            .split('/')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(ARCHIVE_FILE)),
        "reserved archive path"
    );
    let path = Path::new(name);
    let mut pieces = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                pieces.push(part.to_str().ok_or_else(|| anyhow!("non-UTF-8 path"))?)
            }
            _ => bail!("package path is absolute or traverses directories"),
        }
    }
    ensure!(!pieces.is_empty(), "package path is empty");
    Ok(pieces.join("/"))
}

fn verify_references(manifest: &Manifest, contents: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    let mut size = 0;
    for path in manifest.assets.values() {
        let bytes = contents.get(path).context("declared asset is missing")?;
        ensure!(bytes.len() <= 8192, "text asset quota exceeded");
        let text = std::str::from_utf8(bytes).context("asset must be UTF-8 text")?;
        size += serde_json::to_vec(text)?.len();
        ensure!(size <= 16 * 1024, "text asset quota exceeded");
        ensure!(!text.contains('\0'), "binary asset is not supported");
    }
    for reference in manifest.referenced_files() {
        let path =
            normalize_relative(&reference).context("manifest has malformed file reference")?;
        ensure!(
            path == reference,
            "manifest file reference is not canonical"
        );
        ensure!(
            contents.contains_key(&path),
            "manifest references missing file: {path}"
        );
    }
    Ok(())
}

fn write_staged(
    root: &Path,
    contents: &BTreeMap<String, Vec<u8>>,
    archive: &[u8],
) -> Result<BTreeMap<String, InventoryEntry>> {
    let mut files = Vec::with_capacity(contents.len());
    for (path, content) in contents {
        let target = root.join(path);
        let parent = target
            .parent()
            .ok_or_else(|| anyhow!("invalid staged path"))?;
        fs::create_dir_all(parent)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        output.write_all(content)?;
        output.sync_all()?;
        files.push(InventoryEntry {
            path: path.clone(),
            sha256: hex_digest(content),
            bytes: content.len() as u64,
        });
    }
    let mut retained_archive = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(ARCHIVE_FILE))?;
    retained_archive.write_all(archive)?;
    retained_archive.sync_all()?;
    Ok(files
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect())
}

fn verify_file(root: &Path, entry: &InventoryEntry) -> Result<Vec<u8>> {
    let mut ancestor = root.to_path_buf();
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        "package root was replaced"
    );
    for dir in Path::new(&entry.path)
        .parent()
        .context("package entry without parent")?
    {
        ancestor.push(dir);
        ensure!(
            fs::symlink_metadata(&ancestor)?.is_dir(),
            "package directory was replaced"
        );
    }
    let path = root.join(&entry.path);
    let metadata = fs::symlink_metadata(&path)
        .with_context(|| format!("missing package file: {}", entry.path))?;
    ensure!(
        metadata.file_type().is_file() && !metadata.file_type().is_symlink(),
        "package file is not a regular file: {}",
        entry.path
    );
    ensure!(
        metadata.len() == entry.bytes,
        "package file size changed: {}",
        entry.path
    );
    let bytes = read_bounded(&path, MAX_FILE_BYTES)?;
    ensure!(
        hex_digest(&bytes) == entry.sha256,
        "package file digest changed: {}",
        entry.path
    );
    Ok(bytes)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.file_type().is_file() && !metadata.file_type().is_symlink(),
        "expected a regular file: {}",
        path.display()
    );
    ensure!(
        metadata.len() <= limit,
        "file exceeds size limit: {}",
        path.display()
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "file changed while reading: {}",
        path.display()
    );
    Ok(bytes)
}

fn make_read_only(root: &Path, files: &BTreeMap<String, InventoryEntry>) -> Result<()> {
    for entry in files.values() {
        let mut permissions = fs::metadata(root.join(&entry.path))?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(root.join(&entry.path), permissions)?;
    }
    let mut permissions = fs::metadata(root.join(ARCHIVE_FILE))?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(root.join(ARCHIVE_FILE), permissions)?;
    let mut directories = files
        .values()
        .filter_map(|entry| root.join(&entry.path).parent().map(Path::to_path_buf))
        .collect::<Vec<_>>();
    directories.push(root.to_path_buf());
    directories.sort();
    directories.dedup();
    for directory in directories.into_iter().rev() {
        let mut permissions = fs::metadata(&directory)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(directory, permissions)?;
    }
    Ok(())
}

/// Reject links in every directory which is part of the retained package.
/// The destination's parents are deliberately out of scope: they belong to
/// the host-selected installation root, not to archive content.
fn ensure_no_symlink_ancestors(
    root: &Path,
    files: &BTreeMap<String, InventoryEntry>,
) -> Result<()> {
    ensure!(
        fs::symlink_metadata(root)?.file_type().is_dir(),
        "package root was replaced"
    );
    for entry in files.values() {
        let mut ancestor = root.to_path_buf();
        for component in Path::new(&entry.path)
            .parent()
            .context("package entry without parent")?
        {
            ancestor.push(component);
            let metadata = fs::symlink_metadata(&ancestor)?;
            ensure!(
                metadata.file_type().is_dir() && !metadata.file_type().is_symlink(),
                "package directory is not a real directory: {}",
                ancestor.display()
            );
        }
    }
    Ok(())
}

/// Flush the archive's directory hierarchy from leaves to root. Files are
/// individually synced while staging; this makes their names and permissions
/// durable before the top-level publication rename.
#[cfg(not(windows))]
fn sync_package_tree(root: &Path, files: &BTreeMap<String, InventoryEntry>) -> Result<()> {
    let mut directories = files
        .values()
        .filter_map(|entry| root.join(&entry.path).parent().map(Path::to_path_buf))
        .collect::<Vec<_>>();
    directories.push(root.to_path_buf());
    directories.sort();
    directories.dedup();
    for directory in directories.into_iter().rev() {
        sync_directory(&directory)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn sync_retained_archive(root: &Path) -> Result<()> {
    File::open(root.join(ARCHIVE_FILE))
        .context("opening retained archive for sync")?
        .sync_all()
        .context("syncing retained archive")?;
    Ok(())
}

#[cfg(unix)]
pub(super) fn sync_directory(path: &Path) -> Result<()> {
    use rustix::fs::fsync;

    let directory = File::open(path)
        .with_context(|| format!("opening package directory for sync: {}", path.display()))?;
    fsync(&directory).with_context(|| format!("syncing package directory: {}", path.display()))?;
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(super) fn sync_directory(path: &Path) -> Result<()> {
    bail!(
        "durable package publication is unsupported on this platform: {}",
        path.display()
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn publish_no_replace(stage: &Path, destination: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    renameat_with(CWD, stage, CWD, destination, RenameFlags::NOREPLACE).with_context(|| {
        format!(
            "publishing package without replacement: {}",
            destination.display()
        )
    })?;
    Ok(())
}

#[cfg(windows)]
pub(super) fn publish_no_replace(stage: &Path, destination: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW},
        core::PCWSTR,
    };
    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut units: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!units.contains(&0), "invalid package path");
        units.push(0);
        Ok(units)
    }
    let from = wide(stage)?;
    let to = wide(destination)?;
    // SAFETY: both UTF-16 buffers are NUL-terminated and live through the
    // call. The staging directory is a sibling. Never request replacement
    // or a cross-volume copy. Each staged file has already been flushed.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .with_context(|| {
        format!(
            "publishing package without replacement: {}",
            destination.display()
        )
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(super) fn publish_no_replace(_stage: &Path, _destination: &Path) -> Result<()> {
    bail!("atomic no-replace package publication is unsupported on this platform")
}

fn hex_digest(bytes: &[u8]) -> String {
    encode_digest(&Sha256::digest(bytes).into())
}

fn encode_digest(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    use std::sync::{Arc, Barrier};

    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    use super::Package;
    use super::{ArchiveTrust, verify_archive};

    #[test]
    fn checks_declared_text_assets_before_installation() -> anyhow::Result<()> {
        use super::super::pack::pack;
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        let manifest = |path: &str| {
            std::fs::write(
                root.join("plugin.toml"),
                format!(
                    r#"
manifest_version = 1
[plugin]
id = "example.templates"
name = "Templates"
version = "1.0.0"
[assets]
outline = "{path}"
"#
                ),
            )
        };
        let inspect = || super::Package::inspect(&pack(root)?);
        manifest("assets/outline.md")?;
        assert!(inspect().is_err());
        std::fs::create_dir(root.join("assets"))?;
        let path = root.join("assets/outline.md");
        for invalid in [vec![0xff], vec![0], vec![b'a'; 8193], vec![1; 4000]] {
            std::fs::write(&path, invalid)?;
            assert!(inspect().is_err());
        }
        std::fs::write(&path, "# Outline")?;
        assert_eq!(inspect()?.assets["outline"], "assets/outline.md");
        for name in ["plugin.toml", "assets/../plugin.toml", "/assets/outline.md"] {
            manifest(name)?;
            assert!(inspect().is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_nonportable_archive_targets_before_staging() {
        use std::io::{Cursor, Write};
        for name in [
            "../escape",
            "/absolute",
            "alias/../file",
            "a//file",
            "a/./file",
            "con.txt",
            "C:/dir",
            "Scripts/COM2",
            "plugin.TOML",
            "a/.",
            ".PACKAGE.WSPKG",
        ] {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for entry in ["plugin.toml", name] {
                zip.start_file(
                    entry,
                    zip::write::FileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
                zip.write_all(b"x").unwrap();
            }
            let bytes = zip.finish().unwrap().into_inner();
            assert!(super::archive_contents(&bytes).is_err(), "{name}");
        }
    }

    #[test]
    fn rejects_bytes_that_do_not_match_the_pinned_digest() {
        let bytes = b"stored package";
        let expected: [u8; 32] = Sha256::digest(bytes).into();
        assert!(verify_archive(bytes, &ArchiveTrust::Digest(expected)).is_ok());
        assert!(verify_archive(b"stored packagE", &ArchiveTrust::Digest(expected)).is_err());
    }

    #[test]
    fn verifies_detached_publisher_signature_over_archive_bytes() {
        let key = SigningKey::from_bytes(&[9; 32]);
        let bytes = b"signed stored package";
        let signature = key.sign(bytes);
        let trust = ArchiveTrust::PublisherSignature {
            publisher: Box::new(key.verifying_key()),
            signature,
        };
        assert!(verify_archive(bytes, &trust).is_ok());
        assert!(verify_archive(b"modified package", &trust).is_err());
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn concurrent_publishers_cannot_replace_an_installed_package() {
        use std::io::{Cursor, Write};
        use std::thread;

        fn archive(id: &str) -> Vec<u8> {
            let manifest = format!(
                "manifest_version = 1\n[plugin]\nid = \"{id}\"\nname = \"Race test\"\nversion = \"1.0.0\"\n"
            );
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(
                "plugin.toml",
                zip::write::FileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
            zip.finish().unwrap().into_inner()
        }

        let install_root = tempfile::tempdir().unwrap();
        let destination = install_root.path().join("package");
        let start = Arc::new(Barrier::new(2));
        let first = archive("race.first");
        let second = archive("race.second");
        let first_digest: [u8; 32] = Sha256::digest(&first).into();
        let second_digest: [u8; 32] = Sha256::digest(&second).into();

        let first_destination = destination.clone();
        let first_start = Arc::clone(&start);
        let first_thread = thread::spawn(move || {
            first_start.wait();
            Package::install(
                &first_destination,
                &first,
                ArchiveTrust::Digest(first_digest),
            )
        });
        let second_destination = destination.clone();
        let second_start = Arc::clone(&start);
        let second_thread = thread::spawn(move || {
            second_start.wait();
            Package::install(
                &second_destination,
                &second,
                ArchiveTrust::Digest(second_digest),
            )
        });

        let first_result = first_thread.join().unwrap();
        let second_result = second_thread.join().unwrap();
        assert_eq!(
            usize::from(first_result.is_ok()) + usize::from(second_result.is_ok()),
            1
        );

        let expected = if first_result.is_ok() {
            first_digest
        } else {
            second_digest
        };
        let installed = Package::open(&destination, expected).unwrap();
        assert_eq!(installed.digest(), expected);
    }
}
