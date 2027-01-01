use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    SLGP_RAWPATH, ShellLink,
};
use windows::core::{GUID, Interface, PCWSTR};

use super::{create_dir, installed};

pub(super) fn install(executable: &Path, home: &Path) -> Result<String> {
    // SAFETY: This runs on a blocking worker. Balance every successful COM
    // initialization on that same thread after releasing the interfaces.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .context("Initialize the Windows shell")?;
    let result = register_shortcut(executable, home);
    unsafe { CoUninitialize() };
    result
}

fn register_shortcut(executable: &Path, home: &Path) -> Result<String> {
    let programs = programs_folder(&FOLDERID_Programs)?;
    // The installer may have already registered an all-users shortcut.
    let common = programs_folder(&FOLDERID_CommonPrograms).ok();
    register_in(executable, home, &programs, common.as_deref())
}

fn register_in(
    executable: &Path,
    home: &Path,
    programs: &Path,
    common: Option<&Path>,
) -> Result<String> {
    let relative = Path::new("qt").join("qt.lnk");
    let destination = programs.join(&relative);
    if shortcut(&destination).is_some_and(|link| link.is_ours(executable, home)) {
        return Ok(installed(&destination));
    }
    // MSI shortcuts may use the installer's cached icon and installation
    // directory. Preserve those when their target and arguments are correct.
    if !destination.exists()
        && let Some(path) = common.map(|folder| folder.join(relative))
        && shortcut(&path).is_some_and(|link| link.opens(executable))
    {
        return Ok(installed(&path));
    }

    let directory = destination
        .parent()
        .context("Locate the Start menu folder")?;
    create_dir(directory)?;
    let staging = tempfile::tempdir_in(directory).context("Stage the Start menu shortcut")?;
    let shortcut = staging.path().join("qt.lnk");
    write_shortcut(&shortcut, executable, home)?;
    std::fs::rename(&shortcut, &destination)
        .with_context(|| format!("Install {}", destination.display()))?;
    Ok(installed(&destination))
}

fn write_shortcut(shortcut: &Path, executable: &Path, home: &Path) -> Result<()> {
    // SAFETY: COM is initialized on this thread. Each wide path is
    // nul-terminated and valid for the duration of the call.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let target = wide_path(executable);
        link.SetPath(PCWSTR(target.as_ptr()))?;
        link.SetIconLocation(PCWSTR(target.as_ptr()), 0)?;
        link.SetWorkingDirectory(PCWSTR(wide_path(home).as_ptr()))?;
        link.cast::<IPersistFile>()?
            .Save(PCWSTR(wide_path(shortcut).as_ptr()), false)?;
    }
    Ok(())
}

fn programs_folder(id: &GUID) -> Result<PathBuf> {
    // SAFETY: SHGetKnownFolderPath allocates a nul-terminated string on
    // success, which is copied before releasing its COM allocation.
    unsafe {
        let result = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .context("Locate the Start menu Programs folder")?;
        let path = PathBuf::from(OsString::from_wide(result.as_wide()));
        CoTaskMemFree(Some(result.0.cast()));
        Ok(path)
    }
}

struct Shortcut {
    target: PathBuf,
    arguments: Vec<u16>,
    directory: PathBuf,
    icon: PathBuf,
    icon_index: i32,
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl Shortcut {
    fn opens(&self, executable: &Path) -> bool {
        self.arguments.is_empty() && same_path(&self.target, executable)
    }

    fn is_ours(&self, executable: &Path, home: &Path) -> bool {
        self.opens(executable)
            && same_path(&self.directory, home)
            && same_path(&self.icon, executable)
            && self.icon_index == 0
    }
}

fn shortcut(shortcut: &Path) -> Option<Shortcut> {
    if !shortcut.is_file() {
        return None;
    }
    let read = || -> windows::core::Result<Shortcut> {
        let mut target = [0; 32768];
        let mut arguments = [0; 32768];
        let mut directory = [0; 32768];
        let mut icon = [0; 32768];
        let mut icon_index = 0;
        // SAFETY: COM is initialized, the input path is nul-terminated, and
        // GetPath receives a writable buffer.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(PCWSTR(wide_path(shortcut).as_ptr()), Default::default())?;
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            link.GetArguments(&mut arguments)?;
            link.GetWorkingDirectory(&mut directory)?;
            link.GetIconLocation(&mut icon, &mut icon_index)?;
        }
        let units = |buf: &[u16]| buf.iter().position(|&unit| unit == 0).unwrap_or(buf.len());
        let path = |buf: &[u16]| PathBuf::from(OsString::from_wide(&buf[..units(buf)]));
        Ok(Shortcut {
            target: path(&target),
            arguments: arguments[..units(&arguments)].to_vec(),
            directory: path(&directory),
            icon: path(&icon),
            icon_index,
        })
    };
    read().ok()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(test)]
mod tests;
