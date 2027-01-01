//! Run a real Harlowe player in a disposable copy of this test process.
//! An outer job observes the descendants without holding QT's own kill-on-close
//! job open or killing the browser on behalf of the code under test.
use super::player;
use anyhow::{Result, ensure};
use std::{
    fs,
    io::{Read, Write},
    mem::size_of_val,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JobObjectBasicAccountingInformation, QueryInformationJobObject,
    },
};

const CHILD: &str = "QT_TEST_DISPOSABLE_HARLOWE_HOST";
const NAME: &str = "manuscript::sugarcube::forced_exit::abrupt_host_exit";
const READY: &str = "Bracken Pier slot saved in child";

fn members(observer: &OwnedHandle) -> Result<u32> {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: the observer owns the job handle and info is a correctly sized
    // writable buffer of the requested class.
    unsafe {
        QueryInformationJobObject(
            Some(HANDLE(observer.as_raw_handle())),
            JobObjectBasicAccountingInformation,
            std::ptr::from_mut(&mut info).cast(),
            size_of_val(&info) as u32,
            None,
        )?;
    }
    Ok(info.ActiveProcesses)
}

#[test]
#[ignore = "requires Windows and sandboxed Chrome in a disposable session"]
fn abrupt_host_exit() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        // No renderer can be created before the observer has attached.
        let mut gate = [0];
        std::io::stdin().read_exact(&mut gate)?;
        ensure!(gate == [1]);
        return player::with_test_slot(true, || {
            println!("{READY}");
            std::io::stdout().flush()?;
            // Exit normally if the supervisor itself disappears.
            let _ = std::io::stdin().read(&mut [0]);
            Ok(())
        });
    }

    let root = tempfile::tempdir()?;
    let sentinel = root.path().join("qt-story-lookalike/player/keep");
    fs::create_dir_all(sentinel.parent().unwrap())?;
    fs::write(&sentinel, b"sentinel")?;
    let log = root.path().join("child.log");
    // SAFETY: an unnamed, non-inheritable job transfers into an OwnedHandle.
    let observer = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0) };
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            NAME,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .env("TEMP", root.path())
        .env("TMP", root.path())
        .stdin(Stdio::piped())
        .stdout(fs::File::create_new(&log)?)
        .spawn()?;
    let ready = (|| -> Result<std::path::PathBuf> {
        // SAFETY: both handles are owned here. No external PID lookup is used.
        unsafe {
            AssignProcessToJobObject(
                HANDLE(observer.as_raw_handle()),
                HANDLE(child.as_raw_handle()),
            )?;
        }
        child.stdin.as_mut().unwrap().write_all(&[1])?;
        let start = Instant::now();
        while !fs::read_to_string(&log)?.contains(READY) {
            ensure!(
                child.try_wait()?.is_none(),
                "player host exited before save"
            );
            ensure!(
                start.elapsed() < Duration::from_secs(60),
                "player save timed out"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let live = members(&observer)?;
        ensure!(live >= 3, "missing live host, browser or renderer");
        let profiles = || -> Result<Vec<std::path::PathBuf>> {
            let mut found = Vec::new();
            for entry in fs::read_dir(root.path())? {
                let path = entry?.path();
                if path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("qt-story-"))
                    && path.join("player/profile").is_dir()
                {
                    found.push(path);
                }
            }
            Ok(found)
        };
        let profiles_before = profiles()?;
        ensure!(
            profiles_before.len() == 1,
            "expected one disposable profile, found {}",
            profiles_before.len()
        );
        let pinned = &profiles_before[0];
        ensure!(
            fs::rename(pinned, pinned.with_extension("renamed")).is_err(),
            "profile root was unexpectedly renameable"
        );
        eprintln!("private player processes including host before termination: {live}");
        // Keep the observer alive until the profile owner has drained too.
        Ok(pinned.clone())
    })();
    // Kill only the child owned by this test, leaving Chrome to QT's job.
    let started = Instant::now();
    let kill = child.kill();
    drop(child.stdin.take());
    let status = child.wait()?;
    let profile = ready?;
    kill?;
    ensure!(!status.success(), "host exited normally");
    while members(&observer)? != 0 {
        ensure!(
            started.elapsed() < Duration::from_secs(10),
            "browser survived its host"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!(
        "private player processes after termination: 0 in {:?}",
        started.elapsed()
    );
    // Host destructors did not run. Account for residue before the independent
    // fixture owner removes its directory. Never search the user's TEMP.
    ensure!(!profile.try_exists()?, "private profile root survived");
    for entry in fs::read_dir(root.path())? {
        let name = entry?.file_name();
        ensure!(
            name == "qt-story-lookalike" || !name.to_string_lossy().starts_with("qt-story-"),
            "unexpected private profile residue"
        );
    }
    eprintln!("private roots before fixture cleanup: 0");
    ensure!(
        fs::read(&sentinel)? == b"sentinel",
        "sentinel fixture was changed"
    );
    player::with_test_slot(false, || Ok(()))?;
    root.close()?;
    Ok(())
}
