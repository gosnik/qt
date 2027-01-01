//! The headless browser receives only two anonymous pipe handles. Attach it
//! to a kill-on-close job at creation, before any renderer can be spawned.
use super::FLAGS;
use ::windows::{
    Win32::{
        Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0},
        System::{
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
                DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
                PROCESS_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute,
                WaitForSingleObject,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    mem::size_of_val,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const TIMEOUT: Duration = Duration::from_secs(8);

#[cfg(test)]
use crate::story_profile::{Profile, profile_locks, remove_profile};

#[cfg(test)]
#[test]
fn private_profile_retries_locked_files_and_pins_parent() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // Exercise an error outside the original allowlist deterministically.
    let mut pending = true;
    remove_profile(|| {
        if std::mem::take(&mut pending) {
            return Err(io::Error::from_raw_os_error(303)); // ERROR_DELETE_PENDING
        }
        Err(io::ErrorKind::NotFound.into())
    })?;
    let other = tempfile::tempdir()?;
    let marker = other.path().join("unrelated");
    std::fs::write(&marker, b"keep")?;
    let profile = Profile::new()?;
    let path = profile.path().to_owned();
    let held = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(path.join("player/held"))?;
    let player = path.join("player");
    let nested = player.join("nested");
    std::fs::create_dir(&nested)?;
    let hold_directory = |dir: &Path| {
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ};
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(dir)
    };
    let pins = (hold_directory(&player)?, hold_directory(&nested)?);
    let locks = profile_locks(&player);
    assert!(locks.root && !locks.truncated, "{locks:?}");
    assert_eq!((locks.directories, locks.files, locks.unknown), (1, 1, 0));
    drop(pins);
    let locks = profile_locks(&player);
    assert!(!locks.root && locks.directories == 0 && locks.files == 1);
    assert!(std::fs::rename(&path, other.path().join("moved")).is_err());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
    });
    drop(profile);
    release.join().unwrap();
    assert!(!path.try_exists()?);
    assert_eq!(std::fs::read(marker)?, b"keep");
    Ok(())
}

#[test]
fn delayed_sharing_violation_keeps_original_pin_until_release() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let other = tempfile::tempdir()?;
    let marker = other.path().join("unrelated");
    std::fs::write(&marker, b"keep")?;
    let profile = Profile::new()?;
    let path = profile.path().to_owned();
    let held = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(path.join("player/held"))?;
    let start = Instant::now();
    drop(profile);
    assert!(start.elapsed() >= Duration::from_secs(4));
    assert!(path.try_exists()?);
    assert!(std::fs::rename(&path, other.path().join("moved")).is_err());
    let independent = Profile::new()?;
    let independent_path = independent.path().to_owned();
    drop(independent);
    assert!(!independent_path.try_exists()?);
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(10);
    while path.try_exists()? && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!path.try_exists()?);
    assert_eq!(std::fs::read(marker)?, b"keep");
    Ok(())
}

mod exits;

pub(super) struct Process {
    exits: exits::Exits,
    process: OwnedHandle,
    job: OwnedHandle,
}

impl Process {
    pub(super) fn observe_members(&mut self) {
        self.exits.capture(HANDLE(self.job.as_raw_handle()));
    }

    pub(super) fn exited(&self) -> bool {
        // SAFETY: the process handle is owned until after this call.
        unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        use windows::Win32::System::JobObjects::{
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
            QueryInformationJobObject, TerminateJobObject,
        };
        // The main browser may already have exited while renderers still
        // hold files. Wait on the private job's membership, not just the
        // main process. Closing the handle remains the fallback on error.
        let deadline = Instant::now() + Duration::from_secs(2);
        self.observe_members();
        let job = HANDLE(self.job.as_raw_handle());
        // SAFETY: this handle belongs to this player's unnamed job and
        // remains live until after Drop. No other jobs are affected.
        if unsafe { TerminateJobObject(job, 1) }.is_err() {
            #[cfg(test)]
            eprintln!("Twine browser job termination failed");
            return;
        }
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        loop {
            // SAFETY: the query writes to an aligned accounting structure
            // with the size and information class passed below.
            let result = unsafe {
                QueryInformationJobObject(
                    Some(job),
                    JobObjectBasicAccountingInformation,
                    std::ptr::from_mut(&mut info).cast(),
                    size_of_val(&info) as u32,
                    None,
                )
            };
            if result.is_err() {
                #[cfg(test)]
                eprintln!("Twine browser job accounting failed");
                return;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if info.ActiveProcesses == 0 || remaining.is_zero() {
                #[cfg(test)]
                eprintln!(
                    "Twine browser job active={} total={}",
                    info.ActiveProcesses, info.TotalProcesses
                );
                self.exits.wait(deadline);
                return;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    }
}

struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: constructed after successful initialization. The aligned
        // backing allocation in launch outlives this guard.
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

pub(super) fn launch(home: &Path) -> Result<(Process, Pipe)> {
    ensure!(
        Path::new(CHROME).is_file(),
        "Install Google Chrome for all users to play Twine stories."
    );
    let (input, writer) = io::pipe()?;
    let (reader, output) = io::pipe()?;
    let handles = [
        HANDLE(input.as_raw_handle()),
        HANDLE(output.as_raw_handle()),
    ];
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            ..Default::default()
        },
        ..Default::default()
    };
    let exe = wide(OsStr::new(CHROME));
    let cwd = wide(home.as_os_str());
    let mut cmd = format!(
        r#""{CHROME}" --remote-debugging-io-pipes={},{}"#,
        handles[0].0 as usize, handles[1].0 as usize
    );
    for flag in FLAGS {
        cmd.push_str(&format!(r#" "{flag}""#));
    }
    let mut cmd = std::ffi::OsString::from(cmd);
    cmd.push(" \"--user-data-dir=");
    cmd.push(home.join("profile"));
    cmd.push("\"");
    let mut command = wide(&cmd);
    // Windows known-folder discovery needs an actual folder tree. Keep
    // Chrome's temporary user data separate from its default profile path.
    let local = home.join("AppData").join("Local");
    let roaming = home.join("AppData").join("Roaming");
    for dir in [&local, &roaming, &home.join("AppData").join("LocalLow")] {
        std::fs::create_dir_all(dir)?;
    }
    let mut env = Vec::new();
    for key in [
        "APPDATA",
        "LOCALAPPDATA",
        "SystemRoot",
        "TEMP",
        "TMP",
        "USERPROFILE",
    ] {
        let mut entry = std::ffi::OsString::from(format!("{key}="));
        match key {
            "SystemRoot" => {
                entry.push(std::env::var_os(key).context("Missing Windows system directory")?)
            }
            "LOCALAPPDATA" => entry.push(&local),
            "APPDATA" => entry.push(&roaming),
            _ => entry.push(home),
        }
        env.extend(wide(&entry));
    }
    env.push(0);
    // SAFETY: job, pipes and attribute values remain live throughout
    // CreateProcessW. All UTF-16 parameters are terminated, command is mutable
    // and environment has a second trailing NUL. Each newly returned handle
    // transfers exactly once into an OwnedHandle, including on failure paths.
    let process = unsafe {
        let handle = CreateJobObjectW(None, None)?;
        let job = OwnedHandle::from_raw_handle(handle.0);
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        let mut size = 0;
        let _ = InitializeProcThreadAttributeList(None, 2, None, &mut size);
        ensure!(size > 0, "Could not size browser process attributes");
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
        InitializeProcThreadAttributeList(Some(list), 2, None, &mut size)?;
        let attrs = Attributes(list);
        UpdateProcThreadAttribute(
            attrs.0,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            Some(std::ptr::from_ref(&handle).cast()),
            size_of_val(&handle),
            None,
            None,
        )?;
        UpdateProcThreadAttribute(
            attrs.0,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            Some(handles.as_ptr().cast()),
            size_of_val(&handles),
            None,
            None,
        )?;
        let mut start = STARTUPINFOEXW::default();
        start.StartupInfo.cb = size_of_val(&start) as u32;
        start.lpAttributeList = attrs.0;
        let mut pi = PROCESS_INFORMATION::default();
        for pipe in handles {
            SetHandleInformation(pipe, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
        CreateProcessW(
            PCWSTR(exe.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(env.as_ptr().cast()),
            PCWSTR(cwd.as_ptr()),
            &start.StartupInfo,
            &mut pi,
        )?;
        drop(OwnedHandle::from_raw_handle(pi.hThread.0));
        Process {
            exits: exits::Exits::default(),
            process: OwnedHandle::from_raw_handle(pi.hProcess.0),
            job,
        }
    };
    drop((input, output));
    Ok((process, Pipe::new(reader, writer)?))
}

type Request = (Vec<u8>, SyncSender<io::Result<()>>);

// Synchronous Windows pipes have no socket timeout. Bound both directions
// and let closing the process job break blocked OS calls on teardown.
pub(super) struct Pipe {
    incoming: Receiver<io::Result<Vec<u8>>>,
    buffered: io::Cursor<Vec<u8>>,
    outgoing: SyncSender<Request>,
}

fn timeout(error: mpsc::RecvTimeoutError) -> io::Error {
    match error {
        mpsc::RecvTimeoutError::Timeout => {
            io::Error::new(io::ErrorKind::TimedOut, "Browser pipe stopped responding")
        }
        mpsc::RecvTimeoutError::Disconnected => {
            io::Error::new(io::ErrorKind::BrokenPipe, "Browser pipe disconnected")
        }
    }
}

impl Pipe {
    fn new(mut reader: io::PipeReader, mut writer: io::PipeWriter) -> io::Result<Self> {
        let (tx, incoming) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("story-read".into())
            .spawn(move || {
                let mut bytes = [0; 16384];
                loop {
                    let chunk = reader.read(&mut bytes).map(|n| bytes[..n].to_vec());
                    let done = !matches!(&chunk, Ok(v) if !v.is_empty());
                    if tx.send(chunk).is_err() || done {
                        break;
                    }
                }
            })?;
        let (outgoing, rx) = mpsc::sync_channel::<Request>(1);
        std::thread::Builder::new()
            .name("story-write".into())
            .spawn(move || {
                while let Ok((bytes, done)) = rx.recv() {
                    if done.send(writer.write_all(&bytes)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            incoming,
            buffered: io::Cursor::default(),
            outgoing,
        })
    }

    /// A renderer may still be writing the previous frame when the owner
    /// goes away. Keep draining the bounded reader while the writer sends
    /// the final command. Never dispatch new events or wait for a CDP reply.
    pub(super) fn close(&self, exited: impl Fn() -> bool) {
        // Ordinary requests start at 1. Use a browser-level id reserved for
        // shutdown, independent of the disposed target and session.
        let command = b"{\"id\":0,\"method\":\"Browser.close\",\"params\":{}}\0";
        let start = Instant::now();
        let deadline = start + Duration::from_secs(1);
        let (done, status) = mpsc::sync_channel(1);
        let queued = self.outgoing.try_send((command.to_vec(), done)).is_ok();
        let mut readable = true;
        #[cfg(test)]
        let mut drained = 0usize;
        while queued && !exited() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let slice = left.min(Duration::from_millis(20));
            if !readable {
                std::thread::sleep(slice);
                continue;
            }
            match self.incoming.recv_timeout(slice) {
                Ok(Ok(bytes)) if !bytes.is_empty() => {
                    #[cfg(test)]
                    {
                        drained += bytes.len();
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                _ => readable = false,
            }
        }
        #[cfg(test)]
        eprintln!(
            "Twine graceful close queued={queued} written={} leader_exited={} drained_bytes={drained} elapsed_ms={}",
            matches!(status.try_recv(), Ok(Ok(()))),
            exited(),
            start.elapsed().as_millis()
        );
        drop(status);
    }

    pub(super) fn wait_readable(&mut self, duration: Duration) -> io::Result<bool> {
        if (self.buffered.position() as usize) < self.buffered.get_ref().len() {
            return Ok(true);
        }
        match self.incoming.recv_timeout(duration) {
            Ok(Ok(chunk)) if !chunk.is_empty() => {
                self.buffered = io::Cursor::new(chunk);
                Ok(true)
            }
            Ok(Ok(_)) => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Browser pipe closed",
            )),
            Ok(Err(error)) => Err(error),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Browser pipe disconnected",
            )),
        }
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.buffered.position() as usize >= self.buffered.get_ref().len() && !buf.is_empty() {
            self.buffered = io::Cursor::new(self.incoming.recv_timeout(TIMEOUT).map_err(timeout)??);
        }
        self.buffered.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let (done, rx) = mpsc::sync_channel(1);
        self.outgoing
            .try_send((bytes.to_vec(), done))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        rx.recv_timeout(TIMEOUT).map_err(timeout)??;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn graceful_close_drains_burst_and_bounds_stalled_write() -> Result<()> {
    use std::io::BufRead;
    let (commands, writer) = io::pipe()?;
    let (reader, mut frames) = io::pipe()?;
    let pipe = Pipe::new(reader, writer)?;
    // A peer cannot read our close until a burst larger than the reader
    // channel and OS buffer has drained.
    let peer = std::thread::spawn(move || -> io::Result<Vec<u8>> {
        frames.write_all(&vec![1; 1024 * 1024])?;
        let mut request = Vec::new();
        io::BufReader::new(commands).read_until(0, &mut request)?;
        Ok(request)
    });
    pipe.close(|| peer.is_finished());
    drop(pipe);
    let command = peer.join().expect("test peer")?;
    assert_eq!(
        command,
        b"{\"id\":0,\"method\":\"Browser.close\",\"params\":{}}\0"
    );

    // Keep both far ends open without reading. An ordinary write waits
    // eight seconds for acknowledgement, shutdown must not do that.
    let (_commands, writer) = io::pipe()?;
    let (reader, _frames) = io::pipe()?;
    let pipe = Pipe::new(reader, writer)?;
    let (done, _status) = mpsc::sync_channel(1);
    assert!(pipe.outgoing.try_send((vec![1; 1024 * 1024], done)).is_ok());
    let start = Instant::now();
    pipe.close(|| false);
    assert!(start.elapsed() < Duration::from_secs(3));
    Ok(())
}
