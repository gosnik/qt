//! Reuse only compiled code with an identical authority and module set.
//! The parent owns the process, enforces the deadline and never retries a call.
use super::{
    component_worker, script_worker,
    wasm::{MAX_BYTES, MAX_COMPONENT_BYTES},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Write},
    process::{Child, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_WORKERS: usize = 4;
pub(super) const MAX_CALLS: usize = 16;
const IDLE: Duration = Duration::from_secs(15);
type Key = [u8; 32];

struct Worker {
    process: Child,
    key: Option<Key>,
    used: Instant,
    calls: usize,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Pool {
    idle: Vec<Worker>,
    busy: usize,
    reaping: bool,
    closing: bool,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    idle: Vec::new(),
    busy: 0,
    reaping: false,
    closing: false,
});

/// Drop idle children before the CLI or desktop host exits.
pub(super) fn shutdown() {
    if let Ok(mut pool) = POOL.lock() {
        pool.closing = true;
        let idle = std::mem::take(&mut pool.idle);
        drop(pool);
        drop(idle);
    }
}

fn reap() {
    loop {
        thread::sleep(Duration::from_secs(1));
        let Ok(mut pool) = POOL.lock() else { return };
        pool.idle.retain(|worker| worker.used.elapsed() < IDLE);
        if pool.idle.is_empty() {
            pool.reaping = false;
            return;
        }
    }
}

struct Slot {
    reserved: bool,
}

impl Slot {
    fn reserve(key: Option<Key>) -> Result<(Self, Option<Worker>)> {
        let mut pool = POOL
            .lock()
            .map_err(|_| anyhow::anyhow!("script pool unavailable"))?;
        ensure!(!pool.closing, "script host shutting down");
        ensure!(pool.busy < MAX_WORKERS, "script worker capacity reached");
        let worker = pool
            .idle
            .iter()
            .position(|w| w.key == key && w.used.elapsed() < IDLE)
            .map(|index| pool.idle.remove(index));
        if pool.idle.len() + pool.busy >= MAX_WORKERS {
            pool.idle.remove(0);
        }
        pool.busy += 1;
        Ok((Self { reserved: true }, worker))
    }

    fn recycle(mut self, mut worker: Worker) {
        if worker.key.is_none() || worker.calls >= MAX_CALLS {
            return;
        }
        let Ok(mut pool) = POOL.lock() else { return };
        if pool.closing {
            return;
        }
        if !pool.reaping {
            if thread::Builder::new()
                .name("qt-script-reaper".into())
                .spawn(reap)
                .is_err()
            {
                return;
            }
            pool.reaping = true;
        }
        worker.used = Instant::now();
        pool.idle.push(worker);
        pool.busy -= 1;
        self.reserved = false;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if self.reserved
            && let Ok(mut pool) = POOL.lock()
        {
            pool.busy -= 1;
        }
    }
}

fn exchange(mut input: impl Write, mut output: impl Read, data: &[u8]) -> Result<(u8, Vec<u8>)> {
    input.write_all(&(data.len() as u32).to_le_bytes())?;
    input.write_all(data)?;
    input.flush()?;
    let mut status = [0];
    let mut size = [0; 4];
    output.read_exact(&mut status)?;
    output.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    ensure!(len <= MAX_BYTES, "script worker reply exceeds budget");
    let mut reply = vec![0; len];
    output.read_exact(&mut reply)?;
    Ok((status[0], reply))
}

impl Worker {
    fn start(key: Option<Key>) -> Result<Self> {
        let process = component_worker::command(script_worker::ARG)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        Ok(Self {
            process,
            key,
            used: Instant::now(),
            calls: 0,
        })
    }

    fn call(
        &mut self,
        data: &[u8],
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<(u8, Vec<u8>)> {
        let start = Instant::now();
        let mut input = self
            .process
            .stdin
            .take()
            .context("missing script worker input")?;
        let mut output = self
            .process
            .stdout
            .take()
            .context("missing script worker output")?;
        // Full pipes must not prevent killing a worker on timeout. The I/O
        // thread borrows both handles and is joined before the next request.
        let reply = thread::scope(|scope| -> Result<_> {
            let (tx, rx) = mpsc::sync_channel(1);
            let (writer, reader) = (&mut input, &mut output);
            thread::Builder::new().spawn_scoped(scope, move || {
                let _ = tx.send(exchange(writer, reader, data));
            })?;
            loop {
                if cancel.load(Ordering::Acquire) || start.elapsed() >= timeout {
                    let _ = self.process.kill();
                    ensure!(!cancel.load(Ordering::Acquire), "cancelled");
                    bail!("script compilation or execution timed out");
                }
                match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(result) => return result.context(
                        "script worker exchange failed (check worker startup and resource limits)",
                    ),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => bail!("script worker disconnected"),
                }
            }
        })?;
        ensure!(
            start.elapsed() < timeout,
            "script compilation or execution timed out"
        );
        ensure!(!cancel.load(Ordering::Acquire), "cancelled");
        self.process.stdin = Some(input);
        self.process.stdout = Some(output);
        self.calls += 1;
        Ok(reply)
    }
}

pub(super) fn invoke(key: Option<Key>, data: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>> {
    ensure!(
        data.len() <= MAX_COMPONENT_BYTES,
        "script request exceeds budget"
    );
    ensure!(!cancel.load(Ordering::Acquire), "cancelled");
    let timeout = component_worker::timeout("QT_SCRIPT_TIMEOUT_MS")?;
    let start = Instant::now();
    let (slot, mut cached) = Slot::reserve(key)?;
    if let Some(w) = &mut cached
        && w.process.try_wait()?.is_some()
    {
        cached = None;
    }
    let mut worker = match cached {
        Some(worker) => worker,
        _ => Worker::start(key)?,
    };
    let (status, reply) = worker.call(data, cancel, timeout)?;
    match status {
        0 | 2 => {
            if key.is_some() && std::env::var_os("QT_SCRIPT_TIMINGS").is_some() {
                eprintln!(
                    "qt-script AST {} · {} µs",
                    if status == 2 { "hit" } else { "miss" },
                    start.elapsed().as_micros()
                );
            }
            slot.recycle(worker);
            Ok(reply)
        }
        1 => bail!("{}", String::from_utf8_lossy(&reply)),
        _ => bail!("invalid script worker response"),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn late_completion_cannot_restart_a_closed_host() {
        // Run separately so shutdown cannot affect a concurrent host test.
        if std::env::var_os("QT_TEST_POOL_CHILD").is_none() {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .env("QT_TEST_POOL_CHILD", "1")
                .args([
                    "--exact",
                    "workbench::script_pool::tests::late_completion_cannot_restart_a_closed_host",
                ])
                .output()
                .unwrap();
            assert!(
                child.status.success(),
                "{}",
                String::from_utf8_lossy(&child.stdout)
            );
            return;
        }
        let host = script_worker::initialize(&[]);
        let key = Some([1; 32]);
        let held: Vec<_> = (0..MAX_WORKERS)
            .map(|_| Slot::reserve(key).unwrap())
            .collect();
        for _ in 0..100 {
            assert!(
                invoke(None, b"{}", &AtomicBool::default())
                    .unwrap_err()
                    .to_string()
                    .contains("capacity reached")
            );
        }
        drop(held);
        let (slot, _) = Slot::reserve(key).unwrap();
        let process = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        let path = format!("/proc/{}", process.id());
        drop(host);
        slot.recycle(Worker {
            process,
            key,
            used: Instant::now(),
            calls: 1,
        });
        assert!(!std::path::Path::new(&path).exists());
        assert!(Slot::reserve(key).is_err());
        assert_eq!(POOL.lock().unwrap().busy, 0);
    }

    #[test]
    fn invalid_reply_size_is_rejected_before_reading_a_body() {
        let mut header = vec![0];
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        let error = exchange(std::io::sink(), header.as_slice(), b"{}").unwrap_err();
        assert!(error.to_string().contains("reply exceeds budget"));
    }

    #[test]
    fn full_input_pipe_cannot_hide_timeout_or_cancellation() {
        let data = vec![0; MAX_COMPONENT_BYTES];
        for cancel in [true, false] {
            let process = std::process::Command::new("sleep")
                .arg("10")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let path = format!("/proc/{}", process.id());
            let mut worker = Worker {
                process,
                key: None,
                used: Instant::now(),
                calls: 0,
            };
            let cancelled = AtomicBool::default();
            let error = thread::scope(|scope| {
                let timeout = if cancel {
                    scope.spawn(|| {
                        thread::sleep(Duration::from_millis(20));
                        cancelled.store(true, Ordering::Release);
                    });
                    Duration::from_secs(5)
                } else {
                    Duration::from_millis(20)
                };
                worker.call(&data, &cancelled, timeout).unwrap_err()
            });
            drop(worker);
            assert!(
                error
                    .to_string()
                    .contains(if cancel { "cancelled" } else { "timed out" })
            );
            assert!(!std::path::Path::new(&path).exists());
        }
    }
}
