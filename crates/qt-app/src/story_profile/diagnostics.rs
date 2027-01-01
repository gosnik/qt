//! Optional attribution after the strict four-second removal gate has failed.
//! Only paths observed with ERROR_SHARING_VIOLATION enter this query.
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, WIN32_ERROR},
        System::RestartManager::{
            CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
            RmService, RmStartSession,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

pub(super) const REPORT: &str = "QT_STORY_LOCK_REPORT";

pub(super) fn enabled() -> bool {
    std::env::var_os(REPORT).is_some_and(|v| v == "1")
}

struct Session(u32);

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: this handle belongs to a successful RmStartSession here.
        unsafe {
            let _ = RmEndSession(self.0);
        }
    }
}

#[derive(Debug, Default)]
struct Applications {
    harness: usize,
    browser: usize,
    service: usize,
    other: usize,
}

fn query(paths: &[PathBuf]) -> Result<Applications, WIN32_ERROR> {
    let mut handle = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: the writable session key includes room for the trailing NUL.
    let status = unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let session = Session(handle);
    let names: Vec<_> = paths.iter().map(|p| HSTRING::from(p.as_os_str())).collect();
    let files: Vec<_> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
    // SAFETY: names owns the terminated UTF-16 strings until registration returns.
    let status = unsafe { RmRegisterResources(session.0, Some(&files), None, None) };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let mut apps = vec![RM_PROCESS_INFO::default(); 64];
    let mut count = apps.len() as u32;
    let mut needed = 0;
    let mut reasons = 0;
    // SAFETY: count is the writable capacity. An oversized response is
    // inconclusive and never used as an index into the fixed buffer.
    let status = unsafe {
        RmGetList(
            session.0,
            &mut needed,
            &mut count,
            Some(apps.as_mut_ptr()),
            &mut reasons,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let mut found = Applications::default();
    for app in apps.iter().take(count as usize) {
        let end = app
            .strAppName
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(app.strAppName.len());
        let label = String::from_utf16_lossy(&app.strAppName[..end]);
        if app.Process.dwProcessId == std::process::id() {
            found.harness += 1;
        } else if app.ApplicationType == RmService {
            found.service += 1;
        } else if matches!(label.as_str(), "Google Chrome" | "Chromium" | "chrome.exe") {
            found.browser += 1;
        } else {
            found.other += 1;
        }
    }
    Ok(found)
}

pub(super) fn report(paths: &[PathBuf]) {
    let mut cache = 0;
    let mut database = 0;
    for path in paths {
        if path.ancestors().filter_map(|p| p.file_name()).any(|part| {
            matches!(
                part.to_str(),
                Some(
                    "Cache"
                        | "Code Cache"
                        | "GPUCache"
                        | "DawnCache"
                        | "ShaderCache"
                        | "GrShaderCache"
                        | "GraphiteDawnCache"
                )
            )
        }) {
            cache += 1;
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("log" | "ldb" | "sqlite" | "db")
        ) {
            database += 1;
        }
    }
    eprintln!(
        "Twine lock sample files={} cache={cache} database_like={database} applications={:?}",
        paths.len(),
        query(paths)
    );
}

#[test]
#[ignore = "requires Windows Restart Manager in a disposable session"]
fn locked_and_released_file() -> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("private marker");
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&path)?;
    let mut denied = Vec::new();
    let locks = super::inspect_locks(dir.path(), |file| denied.push(file.to_owned()));
    assert_eq!(locks.files, 1);
    assert_eq!(denied.len(), 1);
    assert!(denied[0] == path);
    let found = query(&denied).map_err(|code| anyhow::anyhow!("Restart Manager {code:?}"))?;
    eprintln!("Twine direct lock control {found:?}");
    assert_eq!(found.harness, 1);
    drop(held);
    assert_eq!(super::profile_locks(dir.path()).files, 0);
    let after = query(&denied).map_err(|code| anyhow::anyhow!("Restart Manager {code:?}"))?;
    assert_eq!(after.harness, 0);
    dir.close()?;
    Ok(())
}
