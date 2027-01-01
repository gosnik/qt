use super::*;
use std::fs;

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: this guard is created after successful initialization
        // and stays on the test thread.
        unsafe { CoUninitialize() };
    }
}

fn set_arguments(path: &Path, args: &str) -> Result<()> {
    // SAFETY: COM is initialized and all strings live through the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let persist = link.cast::<IPersistFile>()?;
        persist.Load(PCWSTR(wide_path(path).as_ptr()), Default::default())?;
        let args: Vec<u16> = args.encode_utf16().chain([0]).collect();
        link.SetArguments(PCWSTR(args.as_ptr()))?;
        persist.Save(PCWSTR(wide_path(path).as_ptr()), false)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a built QT executable and a disposable test root"]
fn native_shortcuts_in_disposable_folders() -> Result<()> {
    // SAFETY: balanced by the guard on this thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .context("Initialize COM")?;
    let _com = Com;
    let root = tempfile::Builder::new()
        .prefix("QT shortcut check ")
        .tempdir_in(std::env::var_os("QT_SHORTCUT_TEST_ROOT").context("test root")?)?;
    let home = root.path().join("Home with spaces");
    let programs = root.path().join("User Programs");
    let common = root.path().join("Common Programs");
    let first = root.path().join("First install").join("qt.exe");
    let second = root.path().join("Second install").join("qt.exe");
    for dir in [&home, first.parent().unwrap(), second.parent().unwrap()] {
        fs::create_dir_all(dir)?;
    }
    let source = std::env::var_os("QT_SHORTCUT_TEST_EXE").context("packaged GUI executable")?;
    fs::copy(&source, &first)?;
    fs::copy(&source, &second)?;
    let version = std::process::Command::new(&first)
        .arg("--version")
        .output()?;
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout)?.trim(),
        env!("CARGO_PKG_VERSION")
    );

    let relative = Path::new("qt").join("qt.lnk");
    let dest = programs.join(&relative);
    assert_eq!(
        register_in(&first, &home, &programs, Some(&common))?,
        installed(&dest)
    );
    assert!(shortcut(&dest).unwrap().is_ours(&first, &home));
    let bytes = fs::read(&dest)?;
    register_in(&first, &home, &programs, Some(&common))?;
    assert_eq!(
        fs::read(&dest)?,
        bytes,
        "repeated registration rewrote the link"
    );

    set_arguments(&dest, "--unexpected")?;
    assert!(!shortcut(&dest).unwrap().opens(&first));
    register_in(&first, &home, &programs, Some(&common))?;
    assert!(shortcut(&dest).unwrap().is_ours(&first, &home));
    register_in(&second, &home, &programs, Some(&common))?;
    assert!(shortcut(&dest).unwrap().is_ours(&second, &home));

    let shared = common.join(&relative);
    fs::create_dir_all(shared.parent().unwrap())?;
    write_shortcut(&shared, &first, first.parent().unwrap())?;
    let fresh = root.path().join("Fresh user Programs");
    let shared_bytes = fs::read(&shared)?;
    assert_eq!(
        register_in(&first, &home, &fresh, Some(&common))?,
        installed(&shared)
    );
    assert!(!fresh.exists());
    assert_eq!(fs::read(&shared)?, shared_bytes);
    // A stale user link shadows the common link and must be repaired.
    register_in(&first, &home, &programs, Some(&common))?;
    assert!(shortcut(&dest).unwrap().is_ours(&first, &home));
    set_arguments(&shared, "--unexpected")?;
    register_in(&first, &home, &fresh, Some(&common))?;
    assert!(
        shortcut(&fresh.join("qt/qt.lnk"))
            .unwrap()
            .is_ours(&first, &home)
    );

    let blocked = root.path().join("Not a directory");
    fs::write(&blocked, b"blocked")?;
    assert!(register_in(&first, &home, &blocked, None).is_err());
    eprintln!("verified native shortcut registration, repair, reuse and failure");
    Ok(())
}
