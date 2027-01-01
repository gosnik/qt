//! Keep every lookup relative to an open directory. Each NT name below is a
//! single component. Never re-resolve an absolute path after opening its root.
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::Write,
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, Prefix},
};
use windows::{
    Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::*},
    Win32::{
        Foundation::{
            HANDLE, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, STATUS_ACCESS_DENIED,
            STATUS_CANNOT_DELETE, STATUS_SHARING_VIOLATION, UNICODE_STRING,
        },
        Storage::FileSystem::*,
        System::IO::IO_STATUS_BLOCK,
    },
    core::PWSTR,
};

pub(crate) struct Parent {
    directory: File,
    name: OsString,
}

fn component(name: &OsStr) -> Result<Vec<u16>> {
    let units: Vec<_> = name.encode_wide().collect();
    ensure!(
        !units.is_empty()
            && units.len() <= 255
            && !units.iter().any(|u| matches!(u, 0 | 47 | 58 | 92))
            && !matches!(units.last(), Some(32 | 46)),
        "Choose a normal file or folder name"
    );
    Ok(units)
}

enum Access {
    Directory,
    Read,
    Create,
}

fn child(parent: &File, name: &OsStr, access: Access) -> Result<File> {
    let mut units = component(name)?;
    let bytes = (2 * units.len()) as u16;
    let string = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: PWSTR(units.as_mut_ptr()),
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: HANDLE(parent.as_raw_handle()),
        ObjectName: &string,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        ..Default::default()
    };
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let (rights, mode, flags, sharing) = match access {
        Access::Directory => (
            FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
            FILE_OPEN,
            FILE_DIRECTORY_FILE,
            share,
        ),
        Access::Read => (FILE_GENERIC_READ, FILE_OPEN, FILE_NON_DIRECTORY_FILE, share),
        Access::Create => (
            FILE_GENERIC_WRITE | DELETE,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE,
            FILE_SHARE_MODE(0),
        ),
    };
    let mut handle = HANDLE::default();
    // SAFETY: the parent, name, attributes and output slots live through a
    // synchronous call. Only a successful open transfers ownership to File.
    let file = unsafe {
        NtCreateFile(
            &mut handle,
            rights | SYNCHRONIZE,
            &attrs,
            &mut IO_STATUS_BLOCK::default(),
            None,
            FILE_ATTRIBUTE_NORMAL,
            sharing,
            mode,
            flags | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_REPARSE_POINT,
            None,
            0,
        )
        .ok()
        .with_context(|| format!("Opening {}", name.to_string_lossy()))?;
        File::from_raw_handle(handle.0)
    };
    if !matches!(access, Access::Create) {
        let metadata = file.metadata()?;
        ensure!(
            metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "Choose a path without links or junctions"
        );
        ensure!(
            metadata.is_dir() == matches!(access, Access::Directory),
            "Unexpected file type"
        );
    }
    Ok(file)
}

impl Parent {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        ensure!(
            !path.components().any(|part| part == Component::ParentDir),
            "Parent paths are not permitted"
        );
        let name = path.file_name().context("Choose a file")?.to_owned();
        component(&name)?;
        let absolute = std::path::absolute(path)?;
        let mut parts = absolute
            .parent()
            .context("Choose a directory")?
            .components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            bail!("Choose a drive or share")
        };
        ensure!(
            matches!(
                prefix.kind(),
                Prefix::Disk(_)
                    | Prefix::VerbatimDisk(_)
                    | Prefix::UNC(..)
                    | Prefix::VerbatimUNC(..)
            ) && parts.next() == Some(Component::RootDir),
            "Choose a drive or share"
        );
        let mut root = prefix.as_os_str().to_owned();
        root.push(r"\");
        let mut directory = OpenOptions::new()
            .access_mode((FILE_TRAVERSE | FILE_READ_ATTRIBUTES).0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(root)?;
        for part in parts {
            let Component::Normal(part) = part else {
                bail!("Choose an ordinary folder")
            };
            directory = child(&directory, part, Access::Directory)?;
        }
        Ok(Self { directory, name })
    }

    pub(crate) fn read(&self) -> Result<File> {
        child(&self.directory, &self.name, Access::Read)
    }

    pub(crate) fn publish(&self, bytes: &[u8]) -> Result<()> {
        self.write(bytes, false)
    }

    pub(super) fn replace(&self, bytes: &[u8]) -> Result<()> {
        self.write(bytes, true)
    }

    fn write(&self, bytes: &[u8], replace: bool) -> Result<()> {
        let temp = format!(".qt-edition-{:032x}.tmp", rand::random::<u128>());
        let mut file = child(&self.directory, temp.as_ref(), Access::Create)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            self.rename(&file, replace)
        })();
        if result.is_err() {
            let delete = FILE_DISPOSITION_INFORMATION { DeleteFile: true };
            // SAFETY: only the exclusive temporary handle can be removed.
            unsafe {
                NtSetInformationFile(
                    HANDLE(file.as_raw_handle()),
                    &mut IO_STATUS_BLOCK::default(),
                    (&raw const delete).cast(),
                    size_of::<FILE_DISPOSITION_INFORMATION>() as u32,
                    FileDispositionInformation,
                )
                .ok()
                .context("Removing temporary edition")?;
            }
        }
        result
    }

    fn rename(&self, file: &File, replace: bool) -> Result<()> {
        let units = component(&self.name)?;
        let length = units.len() * 2;
        let size = size_of::<FILE_RENAME_INFORMATION>() + length;
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: pointer-aligned storage holds the header and the complete
        // UTF-16 tail. Only internal saves may replace an existing file.
        unsafe {
            let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
            (*info).Anonymous.ReplaceIfExists = replace;
            (*info).RootDirectory = HANDLE(self.directory.as_raw_handle());
            (*info).FileNameLength = length as u32;
            let tail = info
                .byte_add(offset_of!(FILE_RENAME_INFORMATION, FileName))
                .cast::<u16>();
            tail.copy_from_nonoverlapping(units.as_ptr(), units.len());
            // Readers can briefly prevent deletion on Windows. Keep the
            // synced temporary file and its parent pinned across attempts.
            // Publishing a new edition never retries or replaces a name.
            let mut delays = [5, 10, 20, 40, 80, 100].into_iter();
            loop {
                let status = NtSetInformationFile(
                    HANDLE(file.as_raw_handle()),
                    &mut IO_STATUS_BLOCK::default(),
                    info.cast(),
                    size as u32,
                    FileRenameInformation,
                );
                if replace
                    && matches!(
                        status,
                        STATUS_ACCESS_DENIED | STATUS_SHARING_VIOLATION | STATUS_CANNOT_DELETE
                    )
                    && let Some(ms) = delays.next()
                {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    continue;
                }
                status.ok().context(if replace {
                    "Replacing manuscript file"
                } else {
                    "Publishing a new edition"
                })?;
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, io::Read, os::windows::fs::OpenOptionsExt, process::Command, thread, time::Duration,
    };

    #[test]
    fn held_folder_survives_junction_substitution() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = root.path().join("project");
        let moved = root.path().join("original");
        let outside = root.path().join("outside");
        fs::create_dir(&project)?;
        fs::create_dir(&outside)?;
        fs::write(project.join("café.twee"), "author")?;
        fs::write(outside.join("café.twee"), "outside")?;
        let source = Parent::open(&project.join("café.twee"))?;
        let edition = Parent::open(&project.join("final édition.twee"))?;
        fs::rename(&project, &moved)?;
        let junction = Command::new("cmd.exe")
            .current_dir(root.path())
            .args(["/d", "/c", "mklink", "/J", "project", "outside"])
            .output()?;
        ensure!(
            junction.status.success(),
            "Cannot create test junction: {junction:?}"
        );
        assert_eq!(fs::read(project.join("café.twee"))?, b"outside");
        assert!(Parent::open(&project.join("café.twee")).is_err());
        let mut text = String::new();
        source.read()?.read_to_string(&mut text)?;
        assert_eq!(text, "author");
        edition.publish(b"first")?;
        assert!(edition.publish(b"second").is_err());
        assert_eq!(fs::read(moved.join("final édition.twee"))?, b"first");
        assert!(!outside.join("final édition.twee").exists());
        assert_eq!(fs::read_dir(&moved)?.count(), 2);
        let leaf = Parent::open(&project)?;
        assert!(leaf.read().is_err());
        assert!(leaf.publish(b"replace junction").is_err());
        fs::remove_dir(&project)?;
        Ok(())
    }

    #[test]
    fn streams_and_parent_traversal_are_rejected() -> Result<()> {
        let root = tempfile::tempdir()?;
        for name in [
            "source:private.twee",
            "dir:stream/story.twee",
            "../story.twee",
            "story.twee.",
        ] {
            assert!(Parent::open(&root.path().join(name)).is_err(), "{name}");
        }
        assert_eq!(fs::read_dir(root.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn replace_retries_shared_readers_but_preserves_a_locked_destination() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("edition.twee");
        fs::write(&path, b"original")?;
        let parent = Parent::open(&path)?;

        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)?;
        let dropper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(45));
            drop(handle);
        });
        parent.replace(b"updated")?;
        dropper.join().expect("reader thread panicked");
        assert_eq!(fs::read(&path)?, b"updated");
        assert_eq!(fs::read_dir(root.path())?.count(), 1);

        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)?;
        let result = parent.replace(b"blocked");
        drop(locked);
        assert!(result.is_err());
        assert_eq!(fs::read(&path)?, b"updated");
        assert_eq!(fs::read_dir(root.path())?.count(), 1);
        assert!(parent.publish(b"existing destination").is_err());
        Ok(())
    }
}
