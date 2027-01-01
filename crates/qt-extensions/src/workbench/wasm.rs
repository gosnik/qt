//! Synchronous, invocation-local component execution on the caller's worker.
//! Only the WIT host is linked. The guest has no WASI context or ambient imports.
use anyhow::{Result, anyhow, ensure};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, HasSelf, Linker},
};

wasmtime::component::bindgen!({
    path:"../../sdk/wit",
    world:"workspace-provider",
    imports:{default: trappable},
});

use workspace::plugin::types::{LogLevel, TransportError};
pub(super) const MAX_BYTES: usize = 64 * 1024;
pub(super) const MAX_COMPONENT_BYTES: usize = 4 * 1024 * 1024;
const FUEL: u64 = 5_000_000;
const DEADLINE: Duration = Duration::from_secs(2);

/// Each invocation owns its engine and store, so advancing this engine's epoch
/// cannot interrupt another principal. It also observes cancellation while
/// guest code is running between imported host calls.
struct EpochWatchdog {
    stop: mpsc::Sender<()>,
    thread: Option<thread::JoinHandle<()>>,
}
impl EpochWatchdog {
    fn start(engine: Engine, cancelled: Arc<AtomicBool>) -> Self {
        let (stop, done) = mpsc::channel();
        let thread = thread::spawn(move || {
            let started = Instant::now();
            loop {
                if cancelled.load(Ordering::Relaxed) || started.elapsed() >= DEADLINE {
                    engine.increment_epoch();
                    return;
                }
                if done.recv_timeout(Duration::from_millis(10)).is_ok() {
                    return;
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for EpochWatchdog {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn sandbox<T>(result: Result<T>, cancelled: &AtomicBool) -> Result<T> {
    result.map_err(|error| {
        if cancelled.load(Ordering::Relaxed) {
            return anyhow!("cancelled");
        }
        anyhow!(
            "component sandbox failure: {}",
            error.to_string().chars().take(512).collect::<String>()
        )
    })
}
struct State {
    cancelled: Arc<AtomicBool>,
    budget: u32,
    limits: StoreLimits,
    started: Option<mpsc::SyncSender<()>>,
}
impl State {
    fn tick(&mut self) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(1)
            .ok_or_else(|| anyhow!("component host call budget exhausted"))?;
        Ok(())
    }
}
impl workspace::plugin::types::Host for State {}
impl workspace::plugin::host::Host for State {
    fn read_blob(
        &mut self,
        _handle: String,
        _offset: u64,
        _max_bytes: u32,
    ) -> Result<Result<Vec<u8>, TransportError>> {
        self.tick()?;
        Ok(Err(TransportError {
            code: "DENIED".into(),
            message: "no blob granted for this invocation".into(),
        }))
    }
    fn is_cancelled(&mut self) -> Result<bool> {
        self.tick()?;
        Ok(self.cancelled.load(Ordering::Relaxed))
    }
    fn log(&mut self, _level: LogLevel, message: String) -> Result<Result<(), TransportError>> {
        self.tick()?;
        ensure!(message.len() <= 1024, "component log too large");
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        Ok(Ok(()))
    }
}

fn transport(error: TransportError) -> anyhow::Error {
    anyhow!(
        "component error · {} · {}",
        error.code.chars().take(64).collect::<String>(),
        error.message.chars().take(512).collect::<String>()
    )
}

pub(super) fn invoke(bytes: &[u8], request: &[u8], cancelled: Arc<AtomicBool>) -> Result<Vec<u8>> {
    invoke_with_started(bytes, request, cancelled, None)
}

fn component_config() -> Config {
    let mut config = Config::new();
    config
        .wasm_component_model(true)
        .consume_fuel(true)
        .epoch_interruption(true)
        .memory_reservation(16 * 1024 * 1024)
        .memory_guard_size(64 * 1024)
        .memory_reservation_for_growth(0)
        .max_wasm_stack(512 * 1024)
        .cranelift_opt_level(wasmtime::OptLevel::None);
    config
}

fn component_store(
    engine: &Engine,
    cancelled: &Arc<AtomicBool>,
    started: Option<mpsc::SyncSender<()>>,
) -> Result<Store<State>> {
    let state = State {
        cancelled: cancelled.clone(),
        budget: 64,
        started,
        limits: StoreLimitsBuilder::new()
            .memory_size(16 * 1024 * 1024)
            .table_elements(4096)
            .instances(16)
            .tables(4)
            .memories(2)
            .trap_on_grow_failure(true)
            .build(),
    };
    let mut store = Store::new(engine, state);
    store.limiter(|s| &mut s.limits);
    sandbox(store.set_fuel(FUEL), cancelled)?;
    store.set_epoch_deadline(1);
    Ok(store)
}

fn invoke_with_started(
    bytes: &[u8],
    request: &[u8],
    cancelled: Arc<AtomicBool>,
    started: Option<mpsc::SyncSender<()>>,
) -> Result<Vec<u8>> {
    ensure!(
        bytes.len() <= MAX_COMPONENT_BYTES && request.len() <= MAX_BYTES,
        "component or request exceeds budget"
    );
    ensure!(!cancelled.load(Ordering::Relaxed), "cancelled");
    let config = component_config();
    let engine = sandbox(Engine::new(&config), &cancelled)?;
    let component = sandbox(Component::from_binary(&engine, bytes), &cancelled)?;
    let mut linker = Linker::<State>::new(&engine);
    sandbox(
        WorkspaceProvider::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state),
        &cancelled,
    )?;
    let mut store = component_store(&engine, &cancelled, started)?;
    let _watchdog = EpochWatchdog::start(engine.clone(), cancelled.clone());
    let world = sandbox(
        WorkspaceProvider::instantiate(&mut store, &component, &linker),
        &cancelled,
    )?;
    let api = world.workspace_plugin_provider();
    sandbox(api.call_initialize(&mut store, b"{}"), &cancelled)?.map_err(transport)?;
    let reply = sandbox(api.call_invoke(&mut store, request), &cancelled)?;
    sandbox(api.call_shutdown(&mut store), &cancelled)?.map_err(transport)?;
    let output = reply.map_err(transport)?;
    ensure!(!cancelled.load(Ordering::Relaxed), "cancelled");
    ensure!(output.len() <= MAX_BYTES, "component result exceeds budget");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, sync::mpsc::sync_channel};

    const REQUEST: &[u8] = br#"{"lengths":[2,3],"angles":[0,0]}"#;

    fn fixture(name: &str) -> Vec<u8> {
        let path = env::var(name).unwrap_or_else(|_| {
            panic!("{name} is set by sdk/check-wasm-limits.sh for this adversarial fixture")
        });
        fs::read(path).expect("read independently compiled Wasm component")
    }

    #[test]
    #[ignore = "requires independently compiled components from sdk/check-wasm-limits.sh"]
    fn cancellation_interrupts_executing_guest_without_poisoning_other_stores() {
        let looping = fixture("QT_WASM_CANCEL_COMPONENT");
        let healthy = fixture("QT_WASM_HEALTHY_COMPONENT");
        let cancelled = Arc::new(AtomicBool::new(false));
        let (started_tx, started_rx) = sync_channel(1);
        let loop_cancelled = cancelled.clone();
        let running = thread::spawn(move || {
            invoke_with_started(&looping, REQUEST, loop_cancelled, Some(started_tx))
        });

        // Receiving the guest's SDK log proves cancellation is set after
        // `invoke` has entered guest code, rather than before dispatch.
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("guest entered its in-flight loop");

        // Set the flag only after guest entry, then invoke a separate store
        // before observing the cancelled result. This catches accidental
        // process-wide epoch signals while giving the watchdog a deterministic
        // cancellation cause (rather than its deadline).
        cancelled.store(true, Ordering::Release);
        let parallel = invoke(&healthy, REQUEST, Arc::new(AtomicBool::new(false)))
            .expect("healthy concurrent invocation");
        assert!(parallel.windows(3).any(|bytes| bytes == b"5.0"));

        let error = running
            .join()
            .expect("in-flight invocation worker")
            .expect_err("cancelled in-flight guest must fail");
        assert_eq!(error.to_string(), "cancelled");

        // Cancellation destroys only this invocation's store; a later one
        // must be just as usable as the concurrently healthy one.
        invoke(&healthy, REQUEST, Arc::new(AtomicBool::new(false)))
            .expect("healthy invocation after cancellation");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod timings;
