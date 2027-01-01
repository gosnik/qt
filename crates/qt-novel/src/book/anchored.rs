//! Directory-relative access for source reads and new editions on Unix.
//! Each directory is opened without following links, then held until the
//! operation completes. A renamed parent cannot redirect later lookups.
use anyhow::{Context, Result, bail, ensure};
use rustix::{
    fs::{self, AtFlags, CWD, Mode, OFlags},
    io::Errno,
};
use std::{
    ffi::OsString,
    fs::File,
    io::Write,
    os::fd::OwnedFd,
    path::{Component, Path},
};

pub(crate) struct Parent {
    directory: OwnedFd,
    name: OsString,
}

impl Parent {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let name = path.file_name().context("Choose a file")?.to_owned();
        let parent = path.parent().context("Choose a parent directory")?;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut directory = fs::openat(
            CWD,
            if parent.is_absolute() { "/" } else { "." },
            flags,
            Mode::empty(),
        )
        .context("Opening base directory")?;
        for component in parent.components() {
            match component {
                Component::RootDir | Component::CurDir => {}
                Component::Normal(part) => {
                    directory = fs::openat(&directory, part, flags, Mode::empty())
                        .with_context(|| format!("Opening directory {}", part.to_string_lossy()))?;
                }
                _ => bail!("Parent paths are not permitted"),
            }
        }
        Ok(Self { directory, name })
    }

    pub(crate) fn read(&self) -> Result<File> {
        let fd = fs::openat(
            &self.directory,
            self.name.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .context("Opening source file")?;
        let file = File::from(fd);
        ensure!(
            file.metadata()?.is_file(),
            "Choose a regular Twine or Twee file"
        );
        Ok(file)
    }

    pub(crate) fn publish(&self, bytes: &[u8]) -> Result<()> {
        // O_EXCL prevents an existing file or link from being opened. The
        // temporary name is unpredictable and remains in the held directory.
        let mut temporary = None;
        for _ in 0..16 {
            let name = format!(".qt-edition-{:032x}.tmp", rand::random::<u128>());
            match fs::openat(
                &self.directory,
                name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            ) {
                Ok(fd) => {
                    temporary = Some((
                        Temp {
                            directory: &self.directory,
                            name,
                        },
                        File::from(fd),
                    ));
                    break;
                }
                Err(Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let (mut temp, mut file) =
            temporary.context("Could not allocate an edition temporary file")?;
        file.write_all(bytes)?;
        file.sync_all()?;
        // Prefer exclusive rename, including on filesystems without hard links.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        match fs::renameat_with(
            &self.directory,
            temp.name.as_str(),
            &self.directory,
            self.name.as_os_str(),
            fs::RenameFlags::NOREPLACE,
        ) {
            Ok(()) => {
                temp.name.clear();
                return fs::fsync(&self.directory).context("Syncing edition directory");
            }
            Err(Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP) => {}
            Err(error) => {
                return Err(error)
                    .context("Publishing new edition without replacing an existing file");
            }
        }
        // Linking within the same directory atomically creates the destination
        // only if absent. Never replace an existing file.
        fs::linkat(
            &self.directory,
            temp.name.as_str(),
            &self.directory,
            self.name.as_os_str(),
            AtFlags::empty(),
        )
        .context("Publishing new edition without replacing an existing file")?;
        temp.remove()?;
        fs::fsync(&self.directory).context("Syncing edition directory")?;
        Ok(())
    }
}

struct Temp<'a> {
    directory: &'a OwnedFd,
    name: String,
}

impl Temp<'_> {
    fn remove(&mut self) -> Result<()> {
        fs::unlinkat(self.directory, self.name.as_str(), AtFlags::empty())
            .context("Removing edition temporary file")?;
        self.name.clear();
        Ok(())
    }
}

impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if !self.name.is_empty() {
            let _ = fs::unlinkat(self.directory, self.name.as_str(), AtFlags::empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Read, os::unix::fs::symlink};

    #[test]
    fn held_parent_survives_symlink_substitution() -> Result<()> {
        let root = tempfile::tempdir()?;
        let parent = root.path().join("project");
        let moved = root.path().join("original");
        let outside = root.path().join("outside");
        fs::create_dir(&parent)?;
        fs::create_dir(&outside)?;
        fs::write(parent.join("source.twee"), "original")?;
        fs::write(outside.join("source.twee"), "outside")?;
        let source = Parent::open(&parent.join("source.twee"))?;
        let destination = Parent::open(&parent.join("edition.twee"))?;
        fs::rename(&parent, &moved)?;
        symlink(&outside, &parent)?;

        let mut text = String::new();
        source.read()?.read_to_string(&mut text)?;
        assert_eq!(text, "original");
        destination.publish(b"edition")?;
        assert_eq!(fs::read(moved.join("edition.twee"))?, b"edition");
        assert!(!outside.join("edition.twee").exists());
        assert!(Parent::open(&parent.join("source.twee")).is_err());
        assert!(destination.publish(b"replacement").is_err());
        assert_eq!(fs::read(moved.join("edition.twee"))?, b"edition");
        assert_eq!(fs::read_dir(&moved)?.count(), 2);
        Ok(())
    }

    #[test]
    fn leaf_symlink_is_not_read_or_replaced() -> Result<()> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("target");
        let link = root.path().join("link.twee");
        fs::write(&target, "private")?;
        symlink(&target, &link)?;
        let parent = Parent::open(&link)?;
        assert!(parent.read().is_err());
        assert!(parent.publish(b"replacement").is_err());
        assert_eq!(fs::read(&target)?, b"private");
        assert!(fs::symlink_metadata(link)?.file_type().is_symlink());
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }
}
