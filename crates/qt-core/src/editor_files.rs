//! Synchronous, project-confined filesystem access for the desktop editor.
//!
//! Callers must run this blocking API off the UI thread. Every path is relative
//! to the opened project; symlinks are rejected rather than followed. Optimistic
//! saving detects ordinary external edits, but cannot eliminate filesystem
//! time-of-check/time-of-use races from hostile concurrent filesystem changes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

/// Default maximum size of a text file opened by the editor (2 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum number of results returned by [`EditorFiles::find_files`].
pub const MAX_FIND_FILES: usize = 10_000;

/// A non-recursive entry in the editor's project tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorDirEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

/// Text read from a file. `contents` is also its optimistic-save version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorFile {
    pub path: PathBuf,
    pub contents: String,
}

/// Errors returned by [`EditorFiles`].
#[derive(Debug, Error)]
pub enum EditorFileError {
    #[error("project root is not a directory: {0}")]
    NotDirectory(PathBuf),
    #[error("path is not a regular file: {0}")]
    NotFile(PathBuf),
    #[error("path must be project-relative and must not contain `..`: {0}")]
    InvalidPath(PathBuf),
    #[error("symlinks are not permitted in editor paths: {0}")]
    Symlink(PathBuf),
    #[error("path escapes project root: {0}")]
    EscapesRoot(PathBuf),
    #[error("file is too large for the editor ({size} bytes; limit is {limit}): {path}")]
    TooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },
    #[error("file appears to be binary: {0}")]
    Binary(PathBuf),
    #[error("file is not valid UTF-8: {0}")]
    InvalidUtf8(PathBuf),
    #[error("file changed on disk since it was opened: {0}")]
    ExternalChange(PathBuf),
    #[error("I/O error for {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

/// Project-root-confined file operations for the desktop editor.
#[derive(Debug, Clone)]
pub struct EditorFiles {
    root: PathBuf,
    max_file_bytes: u64,
}

impl EditorFiles {
    /// Open an existing project directory. The canonical root is retained for
    /// all later calls, so callers do not reopen it per operation.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, EditorFileError> {
        let supplied = root.as_ref();
        let root = supplied
            .canonicalize()
            .map_err(|source| EditorFileError::Io {
                path: supplied.to_path_buf(),
                source,
            })?;
        if !root.is_dir() {
            return Err(EditorFileError::NotDirectory(root));
        }
        Ok(Self {
            root,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
        })
    }

    pub fn with_max_file_bytes(mut self, max_file_bytes: u64) -> Self {
        self.max_file_bytes = max_file_bytes;
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Create an empty Markdown draft at the project root without replacing an
    /// existing entry. Collisions use an incrementing suffix.
    pub fn create_draft(&self) -> Result<PathBuf, EditorFileError> {
        for suffix in 0_u64.. {
            let relative = match suffix {
                0 => PathBuf::from("Draft.md"),
                suffix => PathBuf::from(format!("Draft-{suffix}.md")),
            };
            let path = self.root.join(&relative);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    drop(file);
                    return Ok(relative);
                }
                // `create_new` fails for every existing directory entry,
                // including a symlink, so no existing path is followed or
                // overwritten.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => return Err(EditorFileError::Io { path, source }),
            }
        }
        unreachable!("u64 suffix range is infinite")
    }

    /// List one directory level, respecting ignore files and excluding `.git`.
    pub fn list_dir(
        &self,
        relative: impl AsRef<Path>,
    ) -> Result<Vec<EditorDirEntry>, EditorFileError> {
        let dir = self.resolve_existing(relative.as_ref(), true)?;
        let mut entries = Vec::new();
        for result in self.walk(&dir, Some(1)) {
            let Ok(entry) = result else { continue };
            let kind = entry.file_type();
            if entry.depth() == 0 || !kind.is_some_and(|kind| kind.is_file() || kind.is_dir()) {
                continue;
            }
            let Ok(path) = self.checked_walk_path(entry.path()) else {
                // A file may disappear, become unreadable, or turn into a
                // symlink while a background tree scan is running.
                continue;
            };
            entries.push(EditorDirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: path
                    .strip_prefix(&self.root)
                    .expect("checked root")
                    .to_path_buf(),
                is_dir: kind.is_some_and(|kind| kind.is_dir()),
            });
        }
        Ok(entries)
    }

    /// Find up to [`MAX_FIND_FILES`] regular files for Quick Open. Paths are
    /// project-relative, ignored files and `.git` are omitted, and no symlink
    /// is returned or followed.
    pub fn find_files(&self) -> Result<Vec<PathBuf>, EditorFileError> {
        let mut files = Vec::new();
        for result in self.walk(&self.root, None) {
            let Ok(entry) = result else { continue };
            if entry.depth() == 0
                || !entry.file_type().is_some_and(|kind| kind.is_file())
                || entry.file_type().is_some_and(|kind| kind.is_symlink())
            {
                continue;
            }
            let Ok(path) = self.checked_walk_path(entry.path()) else {
                continue;
            };
            files.push(
                path.strip_prefix(&self.root)
                    .expect("checked root")
                    .to_path_buf(),
            );
            if files.len() == MAX_FIND_FILES {
                break;
            }
        }
        Ok(files)
    }

    /// Load a bounded UTF-8 text file.
    pub fn load(&self, relative: impl AsRef<Path>) -> Result<EditorFile, EditorFileError> {
        let path = self.resolve_existing(relative.as_ref(), false)?;
        if !fs::metadata(&path)
            .map_err(|source| EditorFileError::Io {
                path: path.clone(),
                source,
            })?
            .is_file()
        {
            return Err(EditorFileError::NotFile(path));
        }
        Ok(EditorFile {
            path: path
                .strip_prefix(&self.root)
                .expect("checked root")
                .to_path_buf(),
            contents: self.read_text(&path)?,
        })
    }

    /// Atomically replace a file after checking that its disk contents are
    /// still `expected_contents`. Existing permissions, including Unix execute
    /// bits, are copied onto the replacement before the rename.
    pub fn save(
        &self,
        relative: impl AsRef<Path>,
        expected_contents: &str,
        contents: &str,
    ) -> Result<(), EditorFileError> {
        let path = self.resolve_existing(relative.as_ref(), false)?;
        if contents.len() as u64 > self.max_file_bytes {
            return Err(EditorFileError::TooLarge {
                path: path.clone(),
                size: contents.len() as u64,
                limit: self.max_file_bytes,
            });
        }
        let metadata = fs::metadata(&path).map_err(|source| EditorFileError::Io {
            path: path.clone(),
            source,
        })?;
        if !metadata.is_file() {
            return Err(EditorFileError::NotFile(path));
        }
        if self.read_text(&path)? != expected_contents {
            return Err(EditorFileError::ExternalChange(path));
        }

        let parent = path.parent().expect("file below root");
        let (temporary, mut file) = self.create_temporary(parent)?;
        let result = (|| -> Result<(), EditorFileError> {
            file.write_all(contents.as_bytes())
                .and_then(|()| file.set_permissions(metadata.permissions()))
                .and_then(|()| file.sync_all())
                .map_err(|source| EditorFileError::Io {
                    path: temporary.clone(),
                    source,
                })?;
            drop(file);
            // Recheck after preparing the replacement to catch concurrent edits.
            if self.read_text(&path)? != expected_contents {
                return Err(EditorFileError::ExternalChange(path.clone()));
            }
            let path = self.resolve_existing(relative.as_ref(), false)?;
            fs::rename(&temporary, &path).map_err(|source| EditorFileError::Io {
                path: path.clone(),
                source,
            })?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn walk(&self, root: &Path, max_depth: Option<usize>) -> ignore::Walk {
        ignore::WalkBuilder::new(root)
            .max_depth(max_depth)
            .hidden(false)
            .ignore(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .parents(true)
            .require_git(false)
            .follow_links(false)
            .sort_by_file_path(|a, b| a.cmp(b))
            .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != ".git")
            .build()
    }

    fn checked_walk_path(&self, path: &Path) -> Result<PathBuf, EditorFileError> {
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| EditorFileError::EscapesRoot(path.to_path_buf()))?;
        self.resolve_existing(relative, false)
    }

    fn resolve_existing(
        &self,
        relative: &Path,
        directory: bool,
    ) -> Result<PathBuf, EditorFileError> {
        self.validate_relative(relative)?;
        let mut current = self.root.clone();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                continue;
            };
            current.push(name);
            let metadata =
                fs::symlink_metadata(&current).map_err(|source| EditorFileError::Io {
                    path: current.clone(),
                    source,
                })?;
            if metadata.file_type().is_symlink() {
                return Err(EditorFileError::Symlink(current));
            }
        }
        let canonical = current
            .canonicalize()
            .map_err(|source| EditorFileError::Io {
                path: current.clone(),
                source,
            })?;
        if !canonical.starts_with(&self.root) {
            return Err(EditorFileError::EscapesRoot(current));
        }
        if directory && !canonical.is_dir() {
            return Err(EditorFileError::NotDirectory(canonical));
        }
        Ok(canonical)
    }

    fn validate_relative(&self, relative: &Path) -> Result<(), EditorFileError> {
        if relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(EditorFileError::InvalidPath(relative.to_path_buf()));
        }
        Ok(())
    }

    fn read_text(&self, path: &Path) -> Result<String, EditorFileError> {
        let metadata = fs::metadata(path).map_err(|source| EditorFileError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if !metadata.is_file() {
            return Err(EditorFileError::NotFile(path.to_path_buf()));
        }
        if metadata.len() > self.max_file_bytes {
            return Err(EditorFileError::TooLarge {
                path: path.to_path_buf(),
                size: metadata.len(),
                limit: self.max_file_bytes,
            });
        }
        let file = File::open(path).map_err(|source| EditorFileError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut bytes = Vec::new();
        file.take(self.max_file_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|source| EditorFileError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        if bytes.len() as u64 > self.max_file_bytes {
            return Err(EditorFileError::TooLarge {
                path: path.to_path_buf(),
                size: bytes.len() as u64,
                limit: self.max_file_bytes,
            });
        }
        if bytes.contains(&0) {
            return Err(EditorFileError::Binary(path.to_path_buf()));
        }
        String::from_utf8(bytes).map_err(|_| EditorFileError::InvalidUtf8(path.to_path_buf()))
    }

    fn create_temporary(&self, parent: &Path) -> Result<(PathBuf, File), EditorFileError> {
        for _ in 0..32 {
            let path = parent.join(format!(".qt-editor-{:016x}.tmp", rand::random::<u64>()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => return Err(EditorFileError::Io { path, source }),
            }
        }
        Err(EditorFileError::Io {
            path: parent.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not allocate editor temporary file",
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_save_preserves_external_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        fs::write(&path, "opened").unwrap();
        let files = EditorFiles::open(dir.path()).unwrap();
        let opened = files.load("note.txt").unwrap();
        fs::write(&path, "external").unwrap();

        assert!(matches!(
            files.save("note.txt", &opened.contents, "mine"),
            Err(EditorFileError::ExternalChange(_))
        ));
        assert_eq!(fs::read_to_string(path).unwrap(), "external");
    }

    #[test]
    fn traversal_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let files = EditorFiles::open(dir.path()).unwrap();
        assert!(matches!(
            files.load("../outside.txt"),
            Err(EditorFileError::InvalidPath(_))
        ));
    }

    #[test]
    fn create_draft_suffixes_collisions_without_replacing_them() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("Draft.md");
        fs::write(&existing, "keep this").unwrap();
        let files = EditorFiles::open(dir.path()).unwrap();

        assert_eq!(files.create_draft().unwrap(), PathBuf::from("Draft-1.md"));
        assert_eq!(fs::read_to_string(existing).unwrap(), "keep this");
        assert_eq!(
            fs::metadata(dir.path().join("Draft-1.md")).unwrap().len(),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn create_draft_does_not_follow_a_colliding_symlink() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("target.md");
        fs::write(&target, "do not touch").unwrap();
        let link = dir.path().join("Draft.md");
        symlink(&target, &link).unwrap();
        let files = EditorFiles::open(dir.path()).unwrap();

        assert_eq!(files.create_draft().unwrap(), PathBuf::from("Draft-1.md"));
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(fs::read_to_string(target).unwrap(), "do not touch");
        assert_eq!(
            fs::metadata(dir.path().join("Draft-1.md")).unwrap().len(),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn fifo_is_refused_without_opening_it() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt as _;

        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("stream");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        let files = EditorFiles::open(dir.path()).unwrap();

        assert!(matches!(
            files.load("stream"),
            Err(EditorFileError::NotFile(_))
        ));
        assert!(files.list_dir("").unwrap().is_empty());
    }
}
