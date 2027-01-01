//! The host executes a single component in a fresh copy of itself. The project
//! lease, selection, approvals and job journal stay in the parent. No filesystem
//! preopens, project path or host credentials are sent to the guest.
use super::wasm::{self, MAX_BYTES, MAX_COMPONENT_BYTES};
use anyhow::{Result, bail, ensure};
use std::{
    io::{Read, Seek, Write},
    process::{Child, Command, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub const ARG: &str = "--qt-component-worker-v1";
const TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(any(target_os = "linux", target_os = "macos"))]
const ADDRESS_BUDGET: u64 = 1024 * 1024 * 1024;

// dyld maps a large shared region before main. Limit additional address
// space relative to this fresh process, before reading any guest data.
#[cfg(target_os = "macos")]
fn address_ceiling() -> Result<u64> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = size_of::<libc::proc_taskinfo>().try_into()?;
    // SAFETY: the output buffer is aligned and sized for PROC_PIDTASKINFO.
    let written = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    ensure!(written == size, "worker virtual size unavailable");
    // SAFETY: proc_pidinfo returned the full task record.
    let initial = unsafe { info.assume_init() }.pti_virtual_size;
    initial
        .checked_add(ADDRESS_BUDGET)
        .ok_or_else(|| anyhow::anyhow!("worker address ceiling overflow"))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn limits(cpu_seconds: u64) -> Result<()> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    for (resource, ceiling) in [
        #[cfg(target_os = "linux")]
        (Resource::As, ADDRESS_BUDGET),
        #[cfg(target_os = "macos")]
        (Resource::As, address_ceiling()?),
        (Resource::Cpu, cpu_seconds),
        (Resource::Core, 0),
        (Resource::Fsize, MAX_BYTES as u64 + 1),
    ] {
        let old = getrlimit(resource);
        let cap = Some(old.current.unwrap_or(ceiling).min(ceiling));
        setrlimit(
            resource,
            Rlimit {
                current: cap,
                maximum: cap,
            },
        )?;
    }
    Ok(())
}

fn execute(mut stream: impl Read) -> Result<Vec<u8>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    limits(8)?;
    #[cfg(target_os = "macos")]
    super::worker_heap::activate()?;
    #[cfg(windows)]
    let _job = super::windows_job::contain(8)?;
    ensure!(std::env::var_os("QT_SAFE_MODE").is_none(), "safe mode");
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    ensure!(size <= MAX_COMPONENT_BYTES, "component exceeds budget");
    let mut component = vec![0; size];
    stream.read_exact(&mut component)?;
    let mut request = Vec::new();
    stream
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut request)?;
    ensure!(request.len() <= MAX_BYTES, "request exceeds budget");
    wasm::invoke(&component, &request, Default::default())
}

/// Private CLI protocol. Run before opening log files or loading agent settings.
pub fn run() -> ExitCode {
    let mut output = std::io::stdout().lock();
    let result = match execute(std::io::stdin().lock()) {
        Ok(reply) => output
            .write_all(&[0])
            .and_then(|_| output.write_all(&reply)),
        Err(error) => {
            let message = format!("{error:#}").chars().take(1024).collect::<String>();
            output
                .write_all(&[1])
                .and_then(|_| output.write_all(message.as_bytes()))
        }
    };
    if result.and_then(|_| output.flush()).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn supervise(mut child: Child, cancelled: &AtomicBool, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                ensure!(
                    start.elapsed() < timeout,
                    "component compilation or execution timed out"
                );
                ensure!(status.success(), "workbench worker terminated ({status})");
                return Ok(());
            }
            Ok(None) if !cancelled.load(Ordering::Acquire) && start.elapsed() < timeout => {
                thread::sleep(
                    Duration::from_millis(5).min(timeout.saturating_sub(start.elapsed())),
                );
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                result?;
                ensure!(!cancelled.load(Ordering::Acquire), "cancelled");
                bail!("component compilation or execution timed out");
            }
        }
    }
}

pub(super) fn timeout(variable: &str) -> Result<Duration> {
    // A host can tighten the deadline but cannot disable the SDK ceiling.
    let timeout = match std::env::var(variable) {
        Ok(value) => {
            let timeout = Duration::from_millis(value.parse()?);
            ensure!(
                !timeout.is_zero() && timeout <= TIMEOUT,
                "{variable} must be in 1..=10000"
            );
            timeout
        }
        Err(std::env::VarError::NotPresent) => TIMEOUT,
        Err(error) => return Err(error.into()),
    };
    Ok(timeout)
}

pub(super) fn command(arg: &str) -> Result<Command> {
    // A development rebuild or atomic installation can replace the launch
    // path. On Linux exec the exact running image, even after unlink.
    #[cfg(target_os = "linux")]
    let executable = "/proc/self/exe";
    #[cfg(not(target_os = "linux"))]
    let executable = std::env::current_exe()?;
    let mut command = Command::new(executable);
    command.arg(arg).env_clear().stderr(Stdio::null());
    Ok(command)
}

pub(super) fn invoke(bytes: &[u8], request: &[u8], cancelled: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(
        bytes.len() <= MAX_COMPONENT_BYTES && request.len() <= MAX_BYTES,
        "component or request exceeds budget"
    );
    ensure!(!cancelled.load(Ordering::Acquire), "cancelled");
    let timeout = timeout("QT_WASM_TIMEOUT_MS")?;
    // Anonymous files avoid blocking a parent on full pipes during cancellation.
    let mut input = tempfile::tempfile()?;
    input.write_all(&(bytes.len() as u32).to_le_bytes())?;
    input.write_all(bytes)?;
    input.write_all(request)?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    let child = command(ARG)?
        .stdin(input)
        .stdout(output.try_clone()?)
        .spawn()?;
    supervise(child, cancelled, timeout)?;
    ensure!(!cancelled.load(Ordering::Acquire), "cancelled");
    output.rewind()?;
    let mut response = Vec::new();
    output
        .take(MAX_BYTES as u64 + 2)
        .read_to_end(&mut response)?;
    ensure!(
        response.len() <= MAX_BYTES + 1,
        "workbench worker reply exceeds budget"
    );
    match response.split_first() {
        Some((0, payload)) => Ok(payload.to_vec()),
        Some((1, message)) => bail!("{}", String::from_utf8_lossy(message)),
        _ => bail!("invalid workbench worker response"),
    }
}

#[cfg(test)]
#[test]
fn stalled_worker_is_reaped_on_timeout_or_cancellation() {
    use std::fs::{File, TryLockError};
    const CHILD: &str = "QT_TEST_STALLED_COMPONENT";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = std::path::PathBuf::from(path);
        let lock = File::create(path.join("lease")).unwrap();
        lock.lock().unwrap();
        File::create(path.join("ready")).unwrap();
        thread::sleep(Duration::from_secs(30));
        return;
    }

    for cancelled in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, dir.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !dir.path().join("ready").exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before locking"
            );
            if start.elapsed() > TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child failed to acquire lease");
            }
            thread::sleep(Duration::from_millis(5));
        }
        let lease = File::options()
            .read(true)
            .write(true)
            .open(dir.path().join("lease"))
            .unwrap();
        assert!(matches!(lease.try_lock(), Err(TryLockError::WouldBlock)));
        #[cfg(target_os = "linux")]
        let path = std::path::PathBuf::from(format!("/proc/{}", child.id()));
        let error = supervise(
            child,
            &AtomicBool::new(cancelled),
            Duration::from_millis(20),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(if cancelled { "cancelled" } else { "timed out" })
        );
        #[cfg(target_os = "linux")]
        assert!(!path.exists());
        lease.try_lock().unwrap();
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn worker_caps_are_local_and_respect_inherited_limits() {
    use rustix::process::{Resource, getrlimit, setrlimit};
    const CHILD: &str = "QT_TEST_COMPONENT_LIMITS_CHILD";
    let caps = [
        #[cfg(target_os = "linux")]
        (Resource::As, ADDRESS_BUDGET),
        #[cfg(target_os = "macos")]
        (Resource::As, u64::MAX),
        (Resource::Cpu, 8),
        (Resource::Core, 0),
        (Resource::Fsize, MAX_BYTES as u64 + 1),
    ];
    let snapshot = || caps.map(|(resource, _)| getrlimit(resource));
    let before = snapshot();
    if std::env::var_os(CHILD).is_none() {
        for mode in ["normal", "restricted"] {
            let result = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(CHILD, mode)
                .env_remove("QT_SAFE_MODE")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert!(String::from_utf8_lossy(&result.stderr).contains("worker limits verified"));
            assert_eq!(snapshot(), before);
        }
        return;
    }
    if std::env::var(CHILD).unwrap() == "restricted" {
        #[cfg(target_os = "macos")]
        {
            let mut limit = getrlimit(Resource::As);
            let tighter = address_ceiling().unwrap() - ADDRESS_BUDGET / 2;
            limit.current = Some(limit.current.unwrap_or(tighter).min(tighter));
            setrlimit(Resource::As, limit).unwrap();
        }
        let mut limit = getrlimit(Resource::Fsize);
        limit.current = Some(limit.current.unwrap_or(4096).min(4096));
        setrlimit(Resource::Fsize, limit).unwrap();
    }
    let inherited = snapshot();
    // Observe the real worker's first read without executing guest code.
    let error = execute(std::io::empty()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
    for ((resource, ceiling), old) in caps.into_iter().zip(inherited) {
        let expected = Some(old.current.unwrap_or(ceiling).min(ceiling));
        let actual = getrlimit(resource);
        #[cfg(target_os = "macos")]
        if resource == Resource::As && std::env::var(CHILD).unwrap() == "normal" {
            // The test harness can grow its own mappings before execute().
            // Check enforcement directly below instead of assuming a fixed baseline.
            assert_eq!(actual.current, actual.maximum);
            assert!(actual.current.unwrap() <= expected.unwrap());
            continue;
        }
        assert_eq!(actual.current, expected, "{resource:?}");
        assert_eq!(actual.maximum, expected, "{resource:?}");
    }
    #[cfg(target_os = "macos")]
    for size in [1024 * 1024, ADDRESS_BUDGET as usize + 64 * 1024 * 1024] {
        // SAFETY: new anonymous mapping, no pointer dereference or fixed address.
        let addr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if addr == libc::MAP_FAILED {
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ENOMEM)
            );
            assert!(size > ADDRESS_BUDGET as usize);
        } else {
            // SAFETY: release exactly the successful mapping above.
            assert_eq!(unsafe { libc::munmap(addr, size) }, 0);
            assert!(size < ADDRESS_BUDGET as usize);
        }
    }
    eprintln!("worker limits verified");
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
#[ignore = "requires QT_WASM_HEALTHY_COMPONENT from sdk/check-wasm-limits.sh"]
fn worker_runs_kinematics_under_limits() {
    const CHILD: &str = "QT_TEST_COMPONENT_HEALTHY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env_remove("QT_SAFE_MODE")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("worker returned 5.0"));
        return;
    }
    let component = std::fs::read(std::env::var_os("QT_WASM_HEALTHY_COMPONENT").unwrap()).unwrap();
    let mut wire = (component.len() as u32).to_le_bytes().to_vec();
    wire.extend(component);
    wire.extend_from_slice(br#"{"lengths":[2,3],"angles":[0,0]}"#);
    let reply = execute(wire.as_slice()).unwrap();
    assert!(reply.windows(3).any(|bytes| bytes == b"5.0"));
    eprintln!("worker returned 5.0");
}
