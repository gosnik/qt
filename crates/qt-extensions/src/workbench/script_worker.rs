//! Only verified source, declared bindings and explicit arguments cross this
//! boundary. The parent retains the package selection and all write authority.
use super::{
    script::{self, Modules},
    script_pool,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Write};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const ARG: &str = "--qt-script-worker-v1";
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Keep this guard alive until shutdown to reap idle workers.
#[must_use]
pub struct Host;

impl Drop for Host {
    fn drop(&mut self) {
        script_pool::shutdown();
    }
}

/// Call before starting threads or loading settings. A worker must evaluate
/// the job locally, without recursively launching a copy of itself.
pub fn initialize(args: &[String]) -> Host {
    if args == [ARG] {
        std::process::exit(if run().is_ok() { 0 } else { 1 });
    }
    ENABLED.store(true, Ordering::Release);
    Host
}

fn run() -> Result<()> {
    serve(std::io::stdin().lock(), std::io::stdout().lock())
}

fn serve(mut input: impl Read, mut output: impl Write) -> Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    super::component_worker::limits(8 * script_pool::MAX_CALLS as u64)?;
    #[cfg(target_os = "macos")]
    super::worker_heap::activate()?;
    #[cfg(windows)]
    let _job = super::windows_job::contain(8 * script_pool::MAX_CALLS as u64)?;
    ensure!(std::env::var_os("QT_SAFE_MODE").is_none(), "safe mode");
    let mut authority = None;
    for _ in 0..script_pool::MAX_CALLS {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        arm_cpu_limit()?;
        let mut header = [0; 4];
        if input.read(&mut header[..1])? == 0 {
            return Ok(());
        }
        input.read_exact(&mut header[1..])?;
        let size = u32::from_le_bytes(header) as usize;
        ensure!(
            size <= super::wasm::MAX_COMPONENT_BYTES,
            "oversized script request"
        );
        let mut data = vec![0; size];
        input.read_exact(&mut data)?;
        let job: Request = serde_json::from_slice(&data)?;
        let key = script::cache_key(&job.source, &job.modules, &job.lock, &job.grants)?;
        ensure!(
            *authority.get_or_insert(key) == key,
            "worker authority changed"
        );
        let (status, reply) = match execute(job) {
            Ok(reply) => (if script::take_hit() { 2 } else { 0 }, reply),
            Err(e) => (
                1,
                format!("{e:#}")
                    .chars()
                    .take(1024)
                    .collect::<String>()
                    .into_bytes(),
            ),
        };
        ensure!(
            reply.len() <= super::wasm::MAX_BYTES,
            "oversized script reply"
        );
        output.write_all(&[status])?;
        output.write_all(&(reply.len() as u32).to_le_bytes())?;
        output.write_all(&reply)?;
        output.flush()?;
    }
    Ok(())
}

// RLIMIT_CPU counts process lifetime, in whole seconds. Move the soft
// threshold with the CPU clock, without raising any inherited hard limit.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn arm_cpu_limit() -> Result<()> {
    use rustix::{
        process::{Resource, getrlimit, setrlimit},
        time::{ClockId, clock_gettime},
    };
    let elapsed = clock_gettime(ClockId::ProcessCPUTime).tv_sec as u64;
    let mut limit = getrlimit(Resource::Cpu);
    limit.current = Some((elapsed + 8).min(limit.maximum.unwrap_or(u64::MAX)));
    setrlimit(Resource::Cpu, limit)?;
    Ok(())
}

pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

#[derive(Deserialize, Serialize)]
pub(super) enum Job {
    Imports,
    Activate,
    Call {
        function: String,
        input: serde_json::Value,
    },
}

#[derive(Serialize, Deserialize)]
struct Request {
    source: String,
    modules: Modules,
    lock: String,
    grants: BTreeSet<String>,
    job: Job,
}

pub(super) fn invoke<T: DeserializeOwned>(
    source: &str,
    modules: &Modules,
    lock: &str,
    grants: &BTreeSet<String>,
    job: Job,
    cancelled: &AtomicBool,
) -> Result<T> {
    let key = if matches!(job, Job::Imports) {
        None
    } else {
        Some(script::cache_key(source, modules, lock, grants)?)
    };
    let data = serde_json::to_vec(&Request {
        source: source.into(),
        modules: modules.clone(),
        lock: lock.into(),
        grants: grants.clone(),
        job,
    })?;
    let reply = script_pool::invoke(key, &data, cancelled)?;
    Ok(serde_json::from_slice(&reply)?)
}

fn execute(request: Request) -> Result<Vec<u8>> {
    let Request {
        source,
        modules,
        lock,
        grants,
        job,
    } = request;
    Ok(match job {
        Job::Imports => serde_json::to_vec(&script::imports(&source)?)?,
        Job::Activate => serde_json::to_vec(&script::register(&source, &modules, &lock, &grants)?)?,
        Job::Call { function, input } => serde_json::to_vec(&script::call(
            &source,
            &modules,
            &lock,
            &grants,
            &function,
            &input,
            &AtomicBool::default(),
        )?)?,
    })
}

#[cfg(all(
    test,
    target_pointer_width = "64",
    any(windows, target_os = "macos", target_os = "linux")
))]
#[test]
fn script_worker_refuses_oversized_allocation_before_reading_guest_input() {
    const CHILD: &str = "QT_TEST_RHAI_BUDGET_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env_remove("QT_SAFE_MODE")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("script budget verified"));
        return;
    }

    struct Probe(bool);
    impl Read for Probe {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            assert!(!self.0);
            self.0 = true;
            // Request capacity only. Never initialize or touch a large region
            // even if the OS unexpectedly accepts the request.
            let mut buffer = Vec::<u8>::new();
            assert!(buffer.try_reserve_exact(1024 * 1024 * 1024 + 1).is_err());
            buffer.try_reserve_exact(4096).unwrap();
            buffer.extend_from_slice(b"still running");
            assert_eq!(buffer, b"still running");
            Ok(0)
        }
    }
    let mut probe = Probe(false);
    let request = serde_json::to_vec(&Request {
        source: "fn run(n) { n + 1 }".into(),
        modules: Modules::default(),
        lock: String::new(),
        grants: BTreeSet::new(),
        job: Job::Call {
            function: "run".into(),
            input: 41.into(),
        },
    })
    .unwrap();
    let mut wire = (request.len() as u32).to_le_bytes().to_vec();
    wire.extend(request);
    let mut reply = Vec::new();
    serve((&mut probe).chain(wire.as_slice()), &mut reply).unwrap();
    assert_eq!(reply, b"\0\x02\0\0\x0042");
    assert!(probe.0);
    eprintln!("script budget verified");
}
