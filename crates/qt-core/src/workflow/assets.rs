//! Content-addressed artifacts retained alongside project workflows.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::WorkflowStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRef {
    hash: String,
    bytes: u64,
}

impl AssetRef {
    pub fn hash(&self) -> &str {
        &self.hash
    }

    pub fn len(&self) -> u64 {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }
}

impl WorkflowStore {
    /// Copy completed output into the project store before publishing a port
    /// value. The receipt is independent of temporary provider upload IDs.
    /// Call on a blocking worker.
    pub fn retain_asset(&self, source: impl Read) -> Result<AssetRef> {
        let directory = self.directory.join("assets");
        fs::create_dir_all(&directory)?;
        let (temp, mut file) = stage_file(&directory)?;
        let result = (|| {
            let asset = digest(source, &mut file)?;
            ensure!(!asset.is_empty(), "Cannot retain an empty workflow asset");
            file.sync_all()?;
            drop(file);
            let path = self.asset_path(&asset)?;
            match fs::hard_link(&temp, &path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    self.copy_asset(&asset, std::io::sink())?;
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("publishing {}", path.display()));
                }
            }
            Ok(asset)
        })();
        let _ = fs::remove_file(&temp);
        result
    }

    /// Stream a retained artifact and verify its receipt. Callers writing to
    /// a destination should stage that destination until this returns Ok.
    pub fn copy_asset(&self, asset: &AssetRef, sink: impl Write) -> Result<()> {
        let path = self.asset_path(asset)?;
        let file =
            File::open(&path).with_context(|| format!("opening workflow asset {}", asset.hash))?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "Workflow asset must be a regular file");
        ensure!(
            metadata.len() == asset.bytes,
            "Workflow asset {} has changed",
            asset.hash
        );
        let actual = digest(file.take(asset.bytes.saturating_add(1)), sink)?;
        ensure!(
            &actual == asset,
            "Workflow asset {} has changed",
            asset.hash
        );
        Ok(())
    }

    fn asset_path(&self, asset: &AssetRef) -> Result<PathBuf> {
        ensure!(
            asset.hash.len() == 64
                && asset
                    .hash
                    .bytes()
                    .all(|ch| matches!(ch, b'0'..=b'9' | b'a'..=b'f')),
            "Invalid workflow asset hash"
        );
        Ok(self.directory.join("assets").join(&asset.hash))
    }
}

fn stage_file(directory: &Path) -> Result<(PathBuf, File)> {
    loop {
        let path = directory.join(format!(".{:032x}.tmp", rand::random::<u128>()));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
}

fn digest(input: impl Read, mut output: impl Write) -> Result<AssetRef> {
    struct Writer<'a, W> {
        output: &'a mut W,
        sha: Sha256,
    }
    impl<W: Write> Write for Writer<'_, W> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let size = self.output.write(bytes)?;
            self.sha.update(&bytes[..size]);
            Ok(size)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.output.flush()
        }
    }
    let mut writer = Writer {
        output: &mut output,
        sha: Sha256::new(),
    };
    let bytes = std::io::copy(&mut std::io::BufReader::new(input), &mut writer)?;
    Ok(AssetRef {
        hash: format!("{:x}", writer.sha.finalize()),
        bytes,
    })
}
