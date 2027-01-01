//! A Windows story profile must outlive the desktop process that uses it.
//! The owner allocates its own directory and never accepts a path to delete.
//! Chrome belongs to the desktop's kill-on-close job, not to this owner.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
    System::Threading::CREATE_NO_WINDOW,
};

#[cfg(test)]
mod diagnostics;

#[cfg(not(test))]
pub(crate) const ARG: &str = "--qt-story-profile-owner";
const HELLO: &[u8] = b"QT-STORY-1\n";
const PREFIX: &str = "qt-story-";
const READY: &str = "QT-STORY-READY ";

pub(crate) struct Profile {
    path: PathBuf,
    owner: Option<Child>,
}

impl Profile {
    pub(crate) fn new() -> Result<Self> {
        let temp = std::env::temp_dir();
        ensure!(
            temp.is_absolute(),
            "Expected an absolute temporary directory"
        );
        let mut cmd = Command::new(std::env::current_exe()?);
        #[cfg(not(test))]
        cmd.arg(ARG);
        #[cfg(test)]
        cmd.args([
            "--exact",
            "story_profile::helper_process",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ]);
        cmd.env_clear();
        #[cfg(test)]
        if diagnostics::enabled() {
            cmd.env(diagnostics::REPORT, "1");
        }
        let mut child = cmd
            .creation_flags(CREATE_NO_WINDOW.0)
            .current_dir(&temp)
            .env(
                "SystemRoot",
                std::env::var_os("SystemRoot").context("Missing Windows system directory")?,
            )
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("Could not start private profile owner")?;
        let output = child
            .stdout
            .take()
            .context("Missing profile owner output")?;
        let (send, received) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("story-profile-start".into())
            .spawn(move || {
                // The Rust test runner can print a preamble on the same stream.
                for line in io::BufReader::new(output.take(4096))
                    .lines()
                    .map_while(Result::ok)
                {
                    if let Some(name) = line.strip_prefix(READY) {
                        let _ = send.send(name.to_owned());
                        #[cfg(not(test))]
                        break;
                    }
                }
            })?;
        child
            .stdin
            .as_mut()
            .context("Missing profile owner input")?
            .write_all(HELLO)?;
        let name = received
            .recv_timeout(Duration::from_secs(10))
            .context("The private profile owner did not start")?;
        ensure!(
            name.strip_prefix(PREFIX).is_some_and(
                |tail| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_alphanumeric())
            ),
            "Invalid private profile name"
        );
        let path = temp.join(name);
        ensure!(
            path.join("player").is_dir() && child.try_wait()?.is_none(),
            "Private profile unavailable"
        );
        Ok(Self {
            path,
            owner: Some(child),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

// Reserve at most eight slow retries per desktop, even for concurrent closes.
// When the desktop itself dies, its last writer closes without a request.
struct RecoverySlot;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

impl Drop for RecoverySlot {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let Some(mut owner) = self.owner.take() else {
            return;
        };
        let slot = ACTIVE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 8).then_some(n + 1)
            })
            .ok()
            .map(|_| RecoverySlot);
        if let Some(mut pipe) = owner.stdin.take() {
            let _ = pipe.write_all(&[u8::from(slot.is_some())]);
        }
        let deadline = Instant::now() + Duration::from_millis(4500);
        loop {
            match owner.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        eprintln!("Twine profile owner failed");
                    }
                    return;
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(15))
                }
                _ => break,
            }
        }
        if let Some(slot) = slot {
            let _ = std::thread::Builder::new()
                .name("story-cleanup".into())
                .spawn(move || {
                    let _slot = slot;
                    let _ = owner.wait();
                });
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "private subprocess, started only by Profile::new"]
fn helper_process() -> Result<()> {
    if !std::env::args_os().any(|arg| arg == "story_profile::helper_process") {
        return Ok(());
    }
    run()?;
    // A forced host exit closes the test runner's output pipe. The private
    // subprocess has finished cleanup and has no test summary to deliver.
    std::process::exit(0)
}

pub(crate) fn run() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut hello = [0; HELLO.len()];
    input.read_exact(&mut hello)?;
    ensure!(hello == HELLO, "Invalid profile handshake");
    let root = tempfile::Builder::new().prefix(PREFIX).tempdir()?;
    let pin = fs::OpenOptions::new()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(root.path())?;
    ensure!(pin.metadata()?.is_dir(), "Invalid player directory");
    let player = root.path().join("player");
    qt_core::tools::create_private_directory(&player)?;
    let name = root
        .path()
        .file_name()
        .and_then(|n| n.to_str())
        .context("Missing private leaf")?;
    // A failed announcement also means the host has gone away.
    let mut request = [0];
    let closed = writeln!(io::stdout(), "\n{READY}{name}")
        .and_then(|()| io::stdout().flush())
        .and_then(|()| input.read_exact(&mut request))
        .is_err();
    if closed {
        // Let the OS finish terminating the browser's job before the first try.
        std::thread::sleep(Duration::from_millis(100));
    }
    let result = cleanup(&player, closed || request == [1]);
    // Never recursively delete a path after releasing its identity pin.
    let path = root.keep();
    drop(pin);
    result?;
    fs::remove_dir(path)?;
    Ok(())
}

fn cleanup(player: &Path, delayed: bool) -> io::Result<()> {
    if let Err(err) = remove_profile(|| fs::remove_dir_all(player)) {
        #[cfg(test)]
        let denied = {
            let mut samples = Vec::new();
            let report = diagnostics::enabled();
            let locks = inspect_locks(player, |path| {
                if report && samples.len() < 64 {
                    samples.push(path.to_owned());
                }
            });
            eprintln!("Twine browser locks {locks:?}");
            samples
        };
        eprintln!(
            "Twine private profile cleanup failed ({:?}, OS code {:?})",
            err.kind(),
            err.raw_os_error()
        );
        #[cfg(test)]
        if !denied.is_empty() {
            diagnostics::report(&denied);
        }
        if !delayed || !matches!(err.raw_os_error(), Some(5 | 32 | 33 | 303)) {
            return Err(err);
        }
        let deadline = Instant::now() + Duration::from_secs(15 * 60);
        let mut delay = Duration::from_secs(1);
        loop {
            std::thread::sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
            match fs::remove_dir_all(player) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(err) if Instant::now() >= deadline => return Err(err),
                Err(_) => delay = (delay * 2).min(Duration::from_secs(15)),
            }
        }
    }
    Ok(())
}

// A concurrent deletion can surface as an uncategorized OS error. Retry
// the same pinned subtree, never a replacement path or a global temp scan.
// This also bounds retries for permanent failures without guessing which
// Windows filesystem codes a particular Rust version will surface.
pub(crate) fn remove_profile(mut remove: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut delay = Duration::from_millis(10);
    loop {
        match remove() {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) if Instant::now() >= deadline => return Err(err),
            Err(_err) => {
                #[cfg(test)]
                eprintln!(
                    "Retrying Twine profile removal (OS code {:?})",
                    _err.raw_os_error()
                );
                std::thread::sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
                delay = (delay * 2).min(Duration::from_millis(160));
            }
        }
    }
}

// Probe delete access without requesting deletion. Only aggregate counts
// leave this test process. A lock may disappear between removal and inspection.
#[cfg(test)]
#[derive(Default, Debug)]
pub(crate) struct ProfileLocks {
    pub(crate) root: bool,
    pub(crate) directories: usize,
    pub(crate) files: usize,
    pub(crate) unknown: usize,
    pub(crate) truncated: bool,
}

#[cfg(test)]
pub(crate) fn profile_locks(root: &Path) -> ProfileLocks {
    inspect_locks(root, |_| {})
}

#[cfg(test)]
fn inspect_locks(root: &Path, mut denied: impl FnMut(&Path)) -> ProfileLocks {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };

    const LIMIT: usize = 2048;
    let mut locks = ProfileLocks::default();
    let mut pending = vec![root.to_owned()];
    let mut budget = LIMIT - 1;
    while let Some(path) = pending.pop() {
        let Ok(meta) = path.symlink_metadata() else {
            locks.unknown += 1;
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            locks.unknown += 1;
            continue;
        }
        if let Err(err) = std::fs::OpenOptions::new()
            .access_mode(DELETE.0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(&path)
        {
            if err.raw_os_error() != Some(32) {
                locks.unknown += 1;
            } else if path == root {
                locks.root = true;
            } else if meta.is_dir() {
                locks.directories += 1;
            } else {
                locks.files += 1;
                denied(&path);
            }
        }
        if meta.is_dir() {
            let Ok(entries) = path.read_dir() else {
                locks.unknown += 1;
                continue;
            };
            for entry in entries {
                if budget == 0 {
                    locks.truncated = true;
                    break;
                }
                budget -= 1;
                match entry {
                    Ok(entry) => pending.push(entry.path()),
                    Err(_) => locks.unknown += 1,
                }
            }
        }
    }
    locks
}
