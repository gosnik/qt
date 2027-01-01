//! Shared project-relative media input guard.
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) fn path(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(
        !relative.is_empty() && !relative.contains('\\'),
        "Invalid project path"
    );
    let root = root.canonicalize()?;
    let mut result = root.clone();
    for component in Path::new(relative).components() {
        let Component::Normal(name) = component else {
            anyhow::bail!("Invalid project path")
        };
        ensure!(
            !name.to_string_lossy().starts_with('.'),
            "Hidden project path"
        );
        result.push(name);
        ensure!(
            !fs::symlink_metadata(&result)?.file_type().is_symlink(),
            "Symlink not allowed"
        );
    }
    ensure!(
        result.is_file() && result.canonicalize()?.starts_with(&root),
        "Not a project file"
    );
    Ok(result)
}

/// Open a validated project file without following substituted path components.
/// The returned handle pins the selected regular file for the caller's read.
pub(super) fn open_source(root: &Path, relative: &str) -> Result<fs::File> {
    let checked = path(root, relative)?;
    #[cfg(unix)]
    {
        use rustix::fs::{self as rfs, CWD, Mode, OFlags};
        let directory_flags =
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut directory = rfs::openat(CWD, "/", directory_flags, Mode::empty())?;
        let parent = checked
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Missing source parent"))?;
        for component in parent.components() {
            match component {
                Component::RootDir => {}
                Component::Normal(name) => {
                    directory = rfs::openat(&directory, name, directory_flags, Mode::empty())?;
                }
                _ => anyhow::bail!("Invalid source parent"),
            }
        }
        let name = checked
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("Missing source file"))?;
        let fd = rfs::openat(
            &directory,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let file = fs::File::from(fd);
        ensure!(file.metadata()?.is_file(), "Not a regular project file");
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        let file = fs::File::open(checked)?;
        ensure!(file.metadata()?.is_file(), "Not a regular project file");
        Ok(file)
    }
}

use super::{Manager, Pin, Selection, SurfaceKind, WorkbenchLock, read};
use anyhow::Context;
use std::collections::BTreeSet;
#[derive(Clone, Debug)]
pub(super) struct Access {
    pub(super) selection: PathBuf,
    pub(super) generation: u64,
    pub(super) owner: Pin,
    view: String,
}

impl Access {
    pub(super) fn new(path: &Path, state: &Selection, id: &str, view: &str) -> Self {
        Self {
            selection: path.into(),
            generation: state.generation,
            owner: state.active[id].clone(),
            view: view.into(),
        }
    }
    pub(super) fn view(&self) -> &str {
        &self.view
    }
    pub(super) fn lease(
        &self,
        m: &Manager,
        root: &Path,
        shared: bool,
        kind: SurfaceKind,
    ) -> Result<Vec<WorkbenchLock>> {
        ensure!(
            std::env::var_os("QT_SAFE_MODE").is_none() && m.selection(root)? == self.selection,
            "Media workbench unavailable for this project"
        );
        let mut locks = vec![m.project_lease(&self.selection, shared)?];
        locks.extend(self.pin_packages(m, kind)?);
        Ok(locks)
    }

    /// The caller holds the project lease. Cross-workbench copies must
    /// pin both package selections before committing a private record.
    pub(super) fn pin_packages(
        &self,
        m: &Manager,
        kind: SurfaceKind,
    ) -> Result<Vec<WorkbenchLock>> {
        let mut locks = Vec::new();
        let state: Selection = read(&self.selection)?;
        ensure!(
            state.generation == self.generation
                && state.active.get(&self.owner.id) == Some(&self.owner)
                && self.owner.grants.contains(kind.grant()),
            "Media workbench selection changed. Reload project packages."
        );
        let mut pending = vec![self.owner.id.clone()];
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let pin = state.active.get(&id).context("Missing media dependency")?;
            locks.push(m.lease(&pin.digest, true)?);
            let package = m.verify_pin(&id, pin, &m.enabled()?)?;
            pending.extend(package.manifest().dependencies.keys().cloned());
        }
        Ok(locks)
    }
    pub(super) fn file(&self, m: &Manager, domain: &str) -> Result<PathBuf> {
        Ok(m.root.join(domain).join(&self.owner.id).join(
            self.selection
                .file_name()
                .context("Missing project identity")?,
        ))
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn opened_source_is_pinned_and_rejects_unsafe_paths() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir_all(root.join("drafts"))?;
        fs::write(root.join("drafts/script.md"), "original")?;
        let mut open = open_source(&root, "drafts/script.md")?;
        fs::rename(root.join("drafts/script.md"), root.join("drafts/old.md"))?;
        fs::write(root.join("drafts/script.md"), "replacement")?;
        let mut text = String::new();
        open.read_to_string(&mut text)?;
        assert_eq!(text, "original");
        for invalid in [
            "../outside.md",
            ".hidden",
            "drafts/../script.md",
            "drafts",
            "",
        ] {
            assert!(open_source(&root, invalid).is_err(), "accepted {invalid}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = temp.path().join("outside.md");
            fs::write(&outside, "private")?;
            symlink(&outside, root.join("drafts/link.md"))?;
            symlink(temp.path(), root.join("escape"))?;
            assert!(open_source(&root, "drafts/link.md").is_err());
            assert!(open_source(&root, "escape/outside.md").is_err());
        }
        Ok(())
    }
}
