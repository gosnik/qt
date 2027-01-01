//! Deterministic builder for development workbench packages.
//!
//! This is intentionally a small, local-only boundary: callers still need to
//! authenticate and install the returned bytes through [`super::archive`].

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, ensure};
use zip::{CompressionMethod, DateTime, ZipWriter, write::FileOptions};

const MANIFEST: &str = "plugin.toml";
const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 4_096;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EXPANDED_BYTES: u64 = 128 * 1024 * 1024;

/// Version of the deterministic bundled Novelist package.
pub const NOVELIST_VERSION: &str = "1.8.0";

/// Build a bounded, stored ZIP package from a directory.
///
/// Entries are sorted by their portable relative path and written with fixed
/// metadata so equal source bytes always produce equal archive bytes. Hidden
/// files and directories are omitted. Symlinks and non-regular files are
/// rejected rather than followed or silently packaged.
pub fn pack(directory: &Path) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(directory)
        .with_context(|| format!("reading package directory: {}", directory.display()))?;
    ensure!(
        metadata.file_type().is_dir() && !metadata.file_type().is_symlink(),
        "package root must be a directory, not a symlink"
    );

    let mut files = BTreeMap::new();
    collect(directory, Path::new(""), &mut files)?;
    ensure!(
        files.contains_key(MANIFEST),
        "package must contain a root {MANIFEST}"
    );

    archive(|writer, options| {
        for (path, source) in files {
            writer.start_file(path, options)?;
            copy_bounded(&source, writer)?;
        }
        Ok(())
    })
}

/// Ship the same reviewed source as the example, including its manifest.
/// No working-directory lookup or implicit activation at startup.
pub fn novelist() -> Result<Vec<u8>> {
    archive(|writer, options| {
        for (path, bytes) in [
            (
                "init.rhai",
                include_bytes!("../../../../examples/workbenches/novelist/init.rhai").as_slice(),
            ),
            (
                "plugin.toml",
                include_bytes!("../../../../examples/workbenches/novelist/plugin.toml").as_slice(),
            ),
            (
                "views.rhai",
                include_bytes!("../../../../examples/workbenches/novelist/views.rhai").as_slice(),
            ),
        ] {
            writer.start_file(path, options)?;
            writer.write_all(bytes)?;
        }
        Ok(())
    })
}

fn archive(
    write: impl FnOnce(&mut ZipWriter<Cursor<Vec<u8>>>, FileOptions) -> Result<()>,
) -> Result<Vec<u8>> {
    let timestamp = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).expect("ZIP epoch is valid");
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(timestamp)
        .unix_permissions(0o644);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    write(&mut writer, options)?;
    let bytes = writer.finish()?.into_inner();
    ensure!(
        bytes.len() <= MAX_ARCHIVE_BYTES,
        "package archive exceeds size limit"
    );
    Ok(bytes)
}

fn collect(root: &Path, relative: &Path, files: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| anyhow!("package paths must be UTF-8"))?;
        ensure!(name.is_ascii(), "package paths must be ASCII");
        let child = relative.join(name);
        let metadata = fs::symlink_metadata(entry.path())?;
        ensure!(
            !metadata.file_type().is_symlink(),
            "package must not contain symlinks: {}",
            child.display()
        );
        if name.starts_with('.') {
            continue;
        }
        if metadata.is_dir() {
            collect(root, &child, files)?;
            continue;
        }
        ensure!(
            metadata.is_file(),
            "package contains a non-regular file: {}",
            child.display()
        );
        ensure!(
            metadata.len() <= MAX_FILE_BYTES,
            "package file exceeds size limit: {}",
            child.display()
        );
        ensure!(files.len() < MAX_ENTRIES, "package has too many files");
        let portable = child
            .to_str()
            .ok_or_else(|| anyhow!("package paths must be UTF-8"))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        ensure!(
            files.insert(portable.clone(), entry.path()).is_none(),
            "duplicate package path: {portable}"
        );
    }
    let total = files.values().try_fold(0_u64, |total, path| {
        let size = fs::symlink_metadata(path)?.len();
        total
            .checked_add(size)
            .ok_or_else(|| anyhow!("package size overflow"))
    })?;
    ensure!(
        total <= MAX_EXPANDED_BYTES,
        "package exceeds expanded size limit"
    );
    Ok(())
}

fn copy_bounded(source: &Path, output: &mut impl Write) -> Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    ensure!(
        metadata.file_type().is_file() && !metadata.file_type().is_symlink(),
        "package file changed or is not regular: {}",
        source.display()
    );
    ensure!(
        metadata.len() <= MAX_FILE_BYTES,
        "package file exceeds size limit: {}",
        source.display()
    );
    let mut input = File::open(source)?;
    let written = std::io::copy(
        &mut Read::by_ref(&mut input).take(MAX_FILE_BYTES + 1),
        output,
    )?;
    ensure!(
        written == metadata.len(),
        "package file changed while reading: {}",
        source.display()
    );
    Ok(())
}

#[test]
fn bundled_novelist_matches_the_sdk_archive() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workbenches/novelist");
    assert_eq!(novelist().unwrap(), pack(&path).unwrap());
}

#[test]
fn bundled_novelist_version_matches_its_manifest() {
    let manifest = super::manifest::Manifest::parse(include_str!(
        "../../../../examples/workbenches/novelist/plugin.toml"
    ))
    .unwrap();
    assert_eq!(NOVELIST_VERSION, manifest.plugin.version.to_string());
}
