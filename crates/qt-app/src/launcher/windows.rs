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
    let relative = Path::new("qt").join("qt.lnk");
    let destination = programs_folder(&FOLDERID_Programs)?.join(&relative);
    // Reuse the native installer's shortcut when it launches this executable.
    let common = programs_folder(&FOLDERID_CommonPrograms)
        .ok()
        .map(|folder| folder.join(relative));
    for path in std::iter::once(&destination).chain(common.as_ref()) {
        if shortcut_targets(path, executable) {
            return Ok(installed(path));
        }
    }

    let directory = destination
        .parent()
        .context("Locate the Start menu folder")?;
    create_dir(directory)?;
    let staging = tempfile::tempdir_in(directory).context("Stage the Start menu shortcut")?;
    let shortcut = staging.path().join("qt.lnk");
    // SAFETY: COM is initialized on this thread. Each wide path is
    // nul-terminated and valid for the duration of the call.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let target = wide_path(executable);
        link.SetPath(PCWSTR(target.as_ptr()))?;
        link.SetIconLocation(PCWSTR(target.as_ptr()), 0)?;
        link.SetWorkingDirectory(PCWSTR(wide_path(home).as_ptr()))?;
        link.cast::<IPersistFile>()?
            .Save(PCWSTR(wide_path(&shortcut).as_ptr()), false)?;
    }
    std::fs::rename(&shortcut, &destination)
        .with_context(|| format!("Install {}", destination.display()))?;
    Ok(installed(&destination))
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

fn shortcut_targets(shortcut: &Path, executable: &Path) -> bool {
    if !shortcut.is_file() {
        return false;
    }
    let read_target = || -> windows::core::Result<PathBuf> {
        let mut target = [0; 32768];
        // SAFETY: COM is initialized, the input path is nul-terminated, and
        // GetPath receives a writable buffer.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(PCWSTR(wide_path(shortcut).as_ptr()), Default::default())?;
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        }
        let end = target
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(target.len());
        Ok(PathBuf::from(OsString::from_wide(&target[..end])))
    };
    read_target().is_ok_and(|target| {
        target == executable
            || matches!(
                (target.canonicalize(), executable.canonicalize()),
                (Ok(target), Ok(executable)) if target == executable
            )
    })
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
