//! Supervised local inference servers (`settings.localModels`).
//!
//! [`LocalModels`] owns the worker processes described by
//! [`LocalModelsConfig`] and replaces the GPU gateway of Plex's ai-stack
//! (`inference/gateway.py`): workers that share an exclusive group never
//! run together, a request for a stopped worker stops the group's other
//! workers, starts it and waits until it answers, and the group stays
//! reserved until the response has been read ([`Lease`]).
//!
//! The same supervisor backs the `local` provider ([`LocalModelsBackend`])
//! used by conversations and the HTTP gateway of `qt-cli serve`.

mod backend;
mod config;
#[cfg(all(test, unix))]
mod fixture;
#[cfg(all(test, unix))]
mod ready_tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use tokio::process::{Child, Command};
use tokio::sync::{OwnedMutexGuard, OwnedRwLockReadGuard};

pub use backend::{LocalModelsBackend, PROVIDER_ID};
pub use config::{
    DEFAULT_GROUP, Launch, LocalModel, LocalModelsConfig, TEXT_PATHS, Upstream, WorkerConfig,
    strata_args,
};

const READY_POLL: Duration = Duration::from_secs(1);
const READY_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// An attached (externally managed) worker gets this long to answer.
const ATTACH_READY_TIMEOUT: Duration = Duration::from_secs(30);

/// Worker supervisor shared by the provider backend and the HTTP gateway.
#[derive(Clone)]
pub struct LocalModels {
    inner: Arc<Inner>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum OwnerKey {
    Group(String),
    Worker(String),
}
impl OwnerKey {
    fn for_worker(worker: &WorkerConfig) -> Self {
        match &worker.group {
            Some(group) => Self::Group(group.clone()),
            None => Self::Worker(worker.id.clone()),
        }
    }
}

struct Inner {
    http: reqwest::Client,
    config: RwLock<Arc<LocalModelsConfig>>,
    groups: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    ungrouped: Mutex<HashMap<String, Arc<tokio::sync::RwLock<()>>>>,
    stopping: Mutex<HashSet<OwnerKey>>,
    transitions: Mutex<HashSet<String>>,
    /// Worker currently owning each exclusive group.
    active: Mutex<HashMap<OwnerKey, Arc<WorkerConfig>>>,
    children: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Child>>>>>,
}

impl std::fmt::Debug for LocalModels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalModels")
            .field("workers", &self.config().workers.len())
            .finish()
    }
}

// Reserve involved worker IDs without holding a synchronous lock over I/O.
// Independent groups with disjoint workers can initialize concurrently.
struct Transition<'a> {
    inner: &'a Inner,
    ids: Vec<String>,
}
impl Drop for Transition<'_> {
    fn drop(&mut self) {
        let mut running = self
            .inner
            .transitions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for id in &self.ids {
            running.remove(id);
        }
    }
}

/// A reserved, ready worker. The exclusive group is released on drop.
pub struct Lease {
    worker: Arc<WorkerConfig>,
    _guard: Option<OwnedMutexGuard<()>>,
    _ungrouped: Option<OwnedRwLockReadGuard<()>>,
}

impl Lease {
    pub fn worker(&self) -> &WorkerConfig {
        &self.worker
    }
}

/// One worker's state for `/health`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkerStatus {
    pub id: String,
    pub kind: String,
    pub group: Option<String>,
    /// The worker owns its exclusive group (or was started and is ungrouped).
    pub active: bool,
    pub managed: bool,
    pub models: Vec<String>,
}

impl Default for LocalModels {
    fn default() -> Self {
        Self::new(reqwest::Client::new())
    }
}

impl LocalModels {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            inner: Arc::new(Inner {
                http,
                config: RwLock::new(Arc::new(LocalModelsConfig::default())),
                groups: Mutex::default(),
                transitions: Mutex::default(),
                ungrouped: Mutex::default(),
                stopping: Mutex::default(),
                active: Mutex::default(),
                children: Mutex::default(),
            }),
        }
    }

    pub fn with_config(http: reqwest::Client, config: LocalModelsConfig) -> Self {
        let models = Self::new(http);
        models.set_config(config);
        models
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    pub fn config(&self) -> Arc<LocalModelsConfig> {
        self.inner
            .config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Replace the configuration. Running workers keep running; a removed
    /// worker is stopped by [`Self::shutdown`].
    pub fn set_config(&self, config: LocalModelsConfig) {
        let mut current = self.inner.config.write().unwrap_or_else(|p| p.into_inner());
        if **current != config {
            *current = Arc::new(config);
        }
    }

    fn group(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.inner
            .groups
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(name.to_string())
            .or_default()
            .clone()
    }

    fn child_slot(&self, worker: &str) -> Arc<tokio::sync::Mutex<Option<Child>>> {
        self.inner
            .children
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(worker.to_string())
            .or_default()
            .clone()
    }

    /// Whether any exclusive group is reserved by a request.
    pub fn busy(&self) -> bool {
        let groups = self.inner.groups.lock().unwrap_or_else(|p| p.into_inner());
        groups.values().any(|g| g.try_lock().is_err())
    }

    /// The worker owning `group`, if one was started.
    pub fn active(&self, group: &str) -> Option<String> {
        self.inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&OwnerKey::Group(group.to_owned()))
            .map(|worker| worker.id.clone())
    }

    pub fn status(&self) -> Vec<WorkerStatus> {
        let config = self.config();
        let active = self
            .inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        config
            .workers
            .iter()
            .map(|w| WorkerStatus {
                id: w.id.clone(),
                kind: w.kind.clone(),
                group: w.group.clone(),
                active: active
                    .get(&OwnerKey::for_worker(w))
                    .is_some_and(|a| a.as_ref() == w),
                managed: w.launch.is_managed(),
                models: w.models.iter().map(|m| m.id.clone()).collect(),
            })
            .collect()
    }

    /// Reserve `worker`'s group, stop the group's other workers, start the
    /// worker and wait until it answers its ready path.
    pub async fn acquire(&self, worker: &str) -> Result<Lease> {
        let config = self.config();
        let definition = config
            .worker(worker)
            .ok_or_else(|| anyhow!("Unknown local model worker '{worker}'"))?;
        self.acquire_routed(definition).await
    }

    /// Bind a route, including its upstream credentials and model rewrite,
    /// to the exact worker definition that owns the response lease.
    pub async fn acquire_routed(&self, routed: &WorkerConfig) -> Result<Lease> {
        if self.config().worker(&routed.id) != Some(routed) {
            bail!(
                "Local model worker '{}' changed after routing; retry",
                routed.id
            );
        }
        let worker = Arc::new(routed.clone());
        let key = OwnerKey::for_worker(&worker);
        let guard = match &worker.group {
            Some(group) => Some(self.group(group).lock_owned().await),
            None => None,
        };
        let ungrouped_lock = if worker.group.is_none() {
            Some(
                self.inner
                    .ungrouped
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .entry(worker.id.clone())
                    .or_default()
                    .clone(),
            )
        } else {
            None
        };
        // Concurrent unchanged ungrouped requests share read leases. Changed
        // definitions need the writer and wait for every prior response.
        let mut write_guard = None;
        if let Some(lock) = &ungrouped_lock {
            let read = lock.clone().read_owned().await;
            let matching = self
                .inner
                .active
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&key)
                .is_some_and(|owner| owner.as_ref() == worker.as_ref());
            let stopping = self
                .inner
                .stopping
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(&key);
            if matching && !stopping && self.config().worker(&worker.id) == Some(worker.as_ref()) {
                self.start_worker(&worker).await?;
                self.wait_ready(&worker).await?;
                if self.config().worker(&worker.id) != Some(worker.as_ref()) {
                    bail!(
                        "Local model worker '{}' changed during readiness; retry",
                        worker.id
                    );
                }
                return Ok(Lease {
                    worker,
                    _guard: None,
                    _ungrouped: Some(read),
                });
            }
            drop(read);
            write_guard = Some(lock.clone().write_owned().await);
        }
        // A queued request must not start an obsolete definition after reload.
        let current = self.config();
        if current.worker(&worker.id) != Some(worker.as_ref()) {
            bail!(
                "Local model worker '{}' changed while waiting; retry",
                worker.id
            );
        }
        let ids: Vec<String> = if let Some(group) = &worker.group {
            current
                .workers
                .iter()
                .filter(|w| w.group.as_ref() == Some(group))
                .map(|w| w.id.clone())
                .collect()
        } else {
            vec![worker.id.clone()]
        };
        {
            let mut running = self
                .inner
                .transitions
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if ids.iter().any(|id| running.contains(id)) {
                bail!("Local model worker transition is already in progress; retry");
            }
            running.extend(ids.iter().cloned());
        }
        let _transition = Transition {
            inner: &self.inner,
            ids: ids.clone(),
        };
        // Never stop a configured peer which is still owned by another group.
        if self
            .inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|(owner_key, owner)| owner_key != &key && ids.contains(&owner.id))
        {
            bail!("A local model worker moved groups; stop it before retrying");
        }
        let previous = self
            .inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&key)
            .cloned();
        if let Some(group) = &worker.group {
            let group_workers: Vec<_> = current
                .workers
                .iter()
                .filter(|w| w.group.as_ref() == Some(group))
                .collect();
            let has_attach = group_workers.iter().any(|w| !w.launch.is_managed())
                || previous.as_ref().is_some_and(|w| !w.launch.is_managed());
            let has_managed = group_workers.iter().any(|w| w.launch.is_managed())
                || previous.as_ref().is_some_and(|w| w.launch.is_managed());
            if has_attach && has_managed {
                bail!("Exclusive group '{group}' mixes externally managed and managed workers");
            }
            let stopping = self
                .inner
                .stopping
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(&key);
            if previous.as_deref() != Some(worker.as_ref()) || stopping {
                if let Some(owner) = &previous {
                    if owner.launch.is_managed() {
                        self.inner
                            .stopping
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .insert(key.clone());
                        self.stop_worker(owner).await?;
                        self.inner
                            .stopping
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .remove(&key);
                    }
                    self.inner
                        .active
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&key);
                }
                // Also stop configured managed peers which may have been started outside QT.
                for other in group_workers.iter().filter(|w| {
                    w.id != worker.id
                        && w.launch.is_managed()
                        && previous.as_ref().is_none_or(|owner| owner.id != w.id)
                }) {
                    self.stop_worker(other).await?;
                }
                tracing::info!(target: "qt_core::local_models", worker = %worker.id, "switching_backend");
            }
        } else if let Some(owner) = &previous
            && (owner.as_ref() != worker.as_ref()
                || self
                    .inner
                    .stopping
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .contains(&key))
        {
            self.inner
                .stopping
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(key.clone());
            self.stop_worker(owner).await?;
            self.inner
                .stopping
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&key);
        }
        if self.config().as_ref() != current.as_ref() {
            bail!("Local model configuration changed before start; retry");
        }
        self.start_worker(&worker).await?;
        self.wait_ready(&worker).await?;
        if self.config().worker(&worker.id) != Some(worker.as_ref()) {
            bail!(
                "Local model worker '{}' changed during readiness; retry",
                worker.id
            );
        }
        Ok(Lease {
            worker,
            _guard: guard,
            _ungrouped: write_guard.map(tokio::sync::OwnedRwLockWriteGuard::downgrade),
        })
    }

    async fn start_worker(&self, worker: &Arc<WorkerConfig>) -> Result<()> {
        let key = OwnerKey::for_worker(worker);
        let record_owner = || {
            self.inner
                .active
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(key.clone(), worker.clone());
        };
        match &worker.launch {
            Launch::Attach => {
                record_owner();
                Ok(())
            }
            Launch::Systemd { unit, user } => {
                // A cancelled systemctl may still have started the service.
                record_owner();
                systemctl(*user, &["start", unit]).await.map(|_| ())
            }
            Launch::Process {
                program,
                args,
                cwd,
                env,
            } => {
                let slot = self.child_slot(&worker.id);
                let mut child = slot.lock().await;
                if let Some(running) = child.as_mut()
                    && running.try_wait()?.is_none()
                {
                    return Ok(());
                }
                *child = None;
                // Keep a matching ungrouped owner visible while restarting.
                // Other shared leases must wait on this slot, not queue for
                // exclusive access behind an outstanding response.
                {
                    let mut active = self.inner.active.lock().unwrap_or_else(|p| p.into_inner());
                    if active.get(&key) != Some(worker) {
                        active.remove(&key);
                    }
                }
                check_local_endpoint(worker).await?;
                let mut command = Command::new(program);
                command
                    .args(args)
                    .envs(env)
                    .stdin(std::process::Stdio::null())
                    .kill_on_drop(true);
                if let Some(cwd) = cwd {
                    command.current_dir(cwd);
                }
                let (stdout, stderr) = log_stdio(worker.log.as_deref());
                command.stdout(stdout).stderr(stderr);
                #[cfg(unix)]
                {
                    command.process_group(0);
                    // A background shell can leave SIGINT ignored across exec.
                    // Restore it only in the new group, before the worker can
                    // install its own graceful shutdown handler.
                    // SAFETY: signal is async-signal-safe on POSIX. The child
                    // hook only sets a constant disposition and reads errno.
                    unsafe {
                        command.pre_exec(|| {
                            if libc::signal(libc::SIGINT, libc::SIG_DFL) == libc::SIG_ERR {
                                return Err(std::io::Error::last_os_error());
                            }
                            Ok(())
                        });
                    }
                }
                tracing::info!(target: "qt_core::local_models", worker = %worker.id, %program, ?args, "start_worker");
                let spawned = command.spawn().with_context(|| {
                    format!(
                        "Cannot start local model worker '{}' ({program})",
                        worker.id
                    )
                })?;
                // No await between spawn and publication. A failed probe or
                // cancelled wait must still leave the child owned for shutdown.
                *child = Some(spawned);
                record_owner();
                Ok(())
            }
        }
    }

    async fn wait_ready(&self, worker: &WorkerConfig) -> Result<()> {
        let timeout = match worker.launch {
            Launch::Attach => worker.ready_timeout.min(ATTACH_READY_TIMEOUT),
            _ => worker.ready_timeout,
        };
        let deadline = Instant::now() + timeout;
        let url = format!("{}{}", worker.base_url, worker.ready_path);
        loop {
            let mut request = self.inner.http.get(&url).timeout(READY_REQUEST_TIMEOUT);
            if let Some(key) = &worker.api_key {
                request = request.bearer_auth(key);
            }
            let ready = request
                .send()
                .await
                .is_ok_and(|response| response.status().is_success());
            // A 2xx alone says nothing about the lifetime of our process.
            if !ready || matches!(worker.launch, Launch::Process { .. }) {
                self.check_alive(worker).await?;
            }
            if ready {
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!(
                    "Local model worker '{}' did not become ready within {} seconds{}",
                    worker.id,
                    timeout.as_secs(),
                    log_hint(worker)
                );
            }
            tokio::time::sleep(READY_POLL).await;
        }
    }

    async fn check_alive(&self, worker: &WorkerConfig) -> Result<()> {
        match &worker.launch {
            Launch::Attach => Ok(()),
            Launch::Systemd { unit, user } => {
                let state =
                    systemctl(*user, &["show", unit, "--property=ActiveState", "--value"]).await?;
                if matches!(state.as_str(), "failed" | "inactive") {
                    let scope = if *user { "--user " } else { "" };
                    bail!("{unit} exited; inspect journalctl {scope}-u {unit}");
                }
                Ok(())
            }
            Launch::Process { .. } => {
                let slot = self.child_slot(&worker.id);
                let mut child = slot.lock().await;
                match child.as_mut().map(Child::try_wait) {
                    Some(Ok(None)) => Ok(()),
                    Some(Ok(Some(status))) => {
                        *child = None;
                        bail!(
                            "Local model worker '{}' exited ({status}){}",
                            worker.id,
                            log_hint(worker)
                        )
                    }
                    Some(Err(e)) => Err(e.into()),
                    None => bail!("Local model worker '{}' is not running", worker.id),
                }
            }
        }
    }

    async fn stop_worker(&self, worker: &WorkerConfig) -> Result<()> {
        match &worker.launch {
            Launch::Attach => Ok(()),
            Launch::Systemd { unit, user } => systemctl(*user, &["stop", unit]).await.map(|_| ()),
            Launch::Process { .. } => {
                let slot = self.child_slot(&worker.id);
                let mut slot = slot.lock().await;
                if let Some(child) = slot.as_mut() {
                    stop_child(&worker.id, child, worker.stop_timeout).await?;
                    *slot = None;
                }
                Ok(())
            }
        }
    }

    /// Stop every managed worker (server shutdown, app exit).
    pub async fn shutdown(&self) {
        let config = self.config();
        let owners: Vec<_> = self
            .inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|(key, worker)| (key.clone(), worker.clone()))
            .collect();
        for (key, worker) in owners {
            match self.stop_worker(&worker).await {
                Ok(()) => {
                    self.inner
                        .active
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&key);
                }
                Err(error) => {
                    tracing::warn!(target: "qt_core::local_models", worker = %worker.id, %error, "stop_failed")
                }
            }
        }
        for worker in &config.workers {
            if let Err(error) = self.stop_worker(worker).await {
                tracing::warn!(target: "qt_core::local_models", worker = %worker.id, %error, "stop_failed");
            }
        }
        // Children of workers removed from the configuration.
        let slots: Vec<(String, Arc<tokio::sync::Mutex<Option<Child>>>)> = self
            .inner
            .children
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (id, slot) in slots {
            let mut slot = slot.lock().await;
            if let Some(child) = slot.as_mut() {
                match stop_child(&id, child, config::DEFAULT_STOP_TIMEOUT).await {
                    Ok(()) => *slot = None,
                    Err(error) => {
                        tracing::warn!(target: "qt_core::local_models", worker = %id, %error, "stop_failed")
                    }
                }
            }
        }
    }
}

fn log_hint(worker: &WorkerConfig) -> String {
    match (&worker.launch, &worker.log) {
        (Launch::Process { .. }, Some(log)) => format!("; see {}", log.display()),
        _ => String::new(),
    }
}

/// Check for a listener before a managed start, without sending a request
/// or a credential. This detects pre-existing listeners, not port ownership
/// changes between the check and the child's bind.
async fn check_local_endpoint(worker: &WorkerConfig) -> Result<()> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let url = reqwest::Url::parse(&worker.base_url)
        .map_err(|_| anyhow!("Invalid endpoint for local model worker '{}'", worker.id))?;
    let Some((host, port)) = url.host_str().zip(url.port_or_known_default()) else {
        bail!("Missing endpoint for local model worker '{}'", worker.id);
    };
    let local = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    let address;
    let candidates = if host.eq_ignore_ascii_case("localhost") {
        &local[..]
    } else {
        let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() else {
            return Ok(());
        };
        if !ip.is_loopback() {
            return Ok(());
        }
        address = [ip];
        &address[..]
    };
    for &ip in candidates {
        let connect = tokio::net::TcpStream::connect((ip, port));
        match tokio::time::timeout(READY_REQUEST_TIMEOUT, connect).await {
            Ok(Ok(_)) => bail!(
                "Local model worker '{}' cannot start because loopback port {port} is already in use. Stop the other server or configure it as an attached worker.",
                worker.id
            ),
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionRefused => {}
            Ok(Err(_)) if candidates.len() == 2 && ip.is_ipv6() => {}
            _ => bail!(
                "Cannot check loopback port {port} for local model worker '{}'",
                worker.id
            ),
        }
    }
    Ok(())
}

fn log_stdio(path: Option<&std::path::Path>) -> (std::process::Stdio, std::process::Stdio) {
    let open = |path: &std::path::Path| -> Option<std::fs::File> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok()?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
    };
    match path.and_then(open) {
        Some(file) => match file.try_clone() {
            Ok(copy) => (file.into(), copy.into()),
            Err(_) => (file.into(), std::process::Stdio::null()),
        },
        None => (std::process::Stdio::null(), std::process::Stdio::null()),
    }
}

/// SIGINT to the worker's process group (Strata and llama.cpp shut down
/// cleanly on it, like the ai-stack units' `KillSignal=SIGINT`), then
/// SIGKILL after `timeout`.
async fn stop_child(id: &str, child: &mut Child, timeout: Duration) -> Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    tracing::info!(target: "qt_core::local_models", worker = %id, "stop_worker");
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: plain signal delivery to the group created at spawn.
        let result = unsafe { libc::kill(-(pid as i32), libc::SIGINT) };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            if child.try_wait()?.is_none() {
                return Err(error).context("Cannot interrupt worker group");
            }
        }
        if let Ok(result) = tokio::time::timeout(timeout, child.wait()).await {
            result?;
            return Ok(());
        }
        // SAFETY: as above. Preserve the child on an unsuccessful stop.
        let result = unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            if child.try_wait()?.is_none() {
                return Err(error).context("Cannot kill worker group");
            }
        }
        child.wait().await?;
        return Ok(());
    }
    #[cfg(not(unix))]
    let _ = timeout;
    child.start_kill()?;
    child.wait().await?;
    Ok(())
}

async fn systemctl(user: bool, args: &[&str]) -> Result<String> {
    let mut command = Command::new("systemctl");
    if user {
        command.arg("--user");
    }
    let output = command
        .kill_on_drop(true)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("Cannot run systemctl")?;
    if !output.status.success() {
        bail!(
            "systemctl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    use super::fixture::Fixture;

    #[tokio::test]
    async fn routed_worker_cannot_change_between_lookup_and_acquisition() {
        let dir = Fixture::new();
        let config = |key| {
            LocalModelsConfig::parse(
                &json!({"workers": [dir.worker("a", "a", json!({"apiKey": key}))]}),
                dir.path(),
            )
        };
        let old = config("old");
        let models = LocalModels::with_config(dir.client(), config("new"));
        let result = models.acquire_routed(old.worker("a").unwrap()).await;
        assert!(
            matches!(result, Err(error) if error.to_string().contains("changed after routing"))
        );
        assert!(models.active(DEFAULT_GROUP).is_none());
        assert!(models.inner.children.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn exclusive_workers_switch_and_stop() {
        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let config = LocalModelsConfig::parse(
            &json!({"workers": [dir.worker("a", a, json!({})), dir.worker("b", b, json!({}))]}),
            dir.path(),
        );
        assert!(config.diagnostics.is_empty(), "{:?}", config.diagnostics);
        let models = LocalModels::with_config(dir.client(), config);

        let lease = models.acquire("a").await.unwrap();
        assert!(dir.open(a));
        assert!(models.busy());
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("a"));
        drop(lease);
        assert!(!models.busy());

        let lease = models.acquire("b").await.unwrap();
        assert_eq!(lease.worker().id, "b");
        assert!(dir.open(b));
        assert!(!dir.open(a), "switching stops the group's other worker");
        drop(lease);

        models.shutdown().await;
        assert!(!dir.open(b));
        assert!(dir.path().join("local-models/a.log").exists());
    }

    #[tokio::test]
    async fn reload_stops_removed_owner_and_refuses_stale_waiter() {
        let dir = Fixture::new();
        let (a, b, c) = ("one", "two", "three");
        let config = |workers: Vec<serde_json::Value>| {
            LocalModelsConfig::parse(&json!({"workers": workers}), dir.path())
        };
        let models = LocalModels::with_config(
            dir.client(),
            config(vec![
                dir.worker("a", a, json!({})),
                dir.worker("b", b, json!({})),
            ]),
        );
        let lease = models.acquire("a").await.unwrap();
        let waiting = models.clone();
        let pending = tokio::spawn(async move { waiting.acquire("b").await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        models.set_config(config(vec![dir.worker("b", c, json!({}))]));
        drop(lease);
        assert!(pending.await.unwrap().is_err());
        assert!(dir.open(a));
        let new_lease = models.acquire("b").await.unwrap();
        assert!(!dir.open(a) && dir.open(c));
        drop(new_lease);
        models.set_config(config(vec![]));
        models.shutdown().await;
        assert!(!dir.open(c));
    }

    #[tokio::test]
    async fn ungrouped_requests_share_startup_without_serializing_leases() {
        let dir = Fixture::new();
        let port = "single";
        let config = LocalModelsConfig::parse(
            &json!({"workers": [dir.worker("free", port, json!({"exclusive":false}))]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let (first, second) = tokio::join!(models.acquire("free"), models.acquire("free"));
        let first = first.unwrap();
        let second = second.unwrap();
        assert!(dir.open(port));
        drop(first);
        assert!(dir.open(port));
        drop(second);
        models.shutdown().await;
        assert!(!dir.open(port));
    }

    #[tokio::test]
    async fn ungrouped_worker_restarts_after_unexpected_exit() {
        let dir = Fixture::new();
        let port = "single";
        let config = LocalModelsConfig::parse(
            &json!({"workers": [dir.worker("free", port, json!({"exclusive":false}))]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let first = models.acquire("free").await.unwrap();
        {
            let slot = models.child_slot("free");
            let mut child = slot.lock().await;
            let child = child.as_mut().unwrap();
            child.start_kill().unwrap();
            child.wait().await.unwrap();
        }
        assert!(!dir.open(port));
        let second = models.acquire("free").await.unwrap();
        assert!(dir.open(port));
        drop((first, second));
        models.shutdown().await;
    }

    #[tokio::test]
    async fn changed_ungrouped_worker_waits_for_existing_lease() {
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let config = |port| {
            LocalModelsConfig::parse(
                &json!({"workers": [dir.worker("free", port, json!({"exclusive":false}))]}),
                dir.path(),
            )
        };
        let models = LocalModels::with_config(dir.client(), config(a));
        let lease = models.acquire("free").await.unwrap();
        models.set_config(config(b));
        let cloned = models.clone();
        let pending = tokio::spawn(async move { cloned.acquire("free").await });
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(dir.open(a) && !dir.open(b) && !pending.is_finished());
        drop(lease);
        let replacement = tokio::time::timeout(Duration::from_secs(5), pending)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!dir.open(a) && dir.open(b));
        drop(replacement);
        models.shutdown().await;
    }

    #[tokio::test]
    async fn reload_during_readiness_does_not_return_stale_lease() {
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let mut slow = dir.worker("a", a, json!({}));
        let script = slow["command"][2].as_str().unwrap().to_owned();
        slow["command"][2] = json!(format!("sleep 1; {script}"));
        let config = |w| LocalModelsConfig::parse(&json!({"workers": [w]}), dir.path());
        let models = LocalModels::with_config(dir.client(), config(slow));
        let cloned = models.clone();
        let pending = tokio::spawn(async move { cloned.acquire("a").await });
        tokio::time::timeout(Duration::from_secs(5), async {
            while models.child_slot("a").lock().await.is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        models.set_config(config(dir.worker("a", b, json!({}))));
        assert!(pending.await.unwrap().is_err());
        assert!(dir.open(a));
        drop(models.acquire("a").await.unwrap());
        assert!(!dir.open(a) && dir.open(b));
        models.shutdown().await;
    }

    #[tokio::test]
    async fn group_name_cannot_collide_with_ungrouped_worker_key() {
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let config = LocalModelsConfig::parse(
            &json!({"workers": [dir.worker("x", a, json!({"exclusive":false})), dir.worker("y", b, json!({"group":"worker:x"}))]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let first = models.acquire("x").await.unwrap();
        let second = models.acquire("y").await.unwrap();
        assert!(dir.open(a) && dir.open(b));
        assert_eq!(models.active("worker:x").as_deref(), Some("y"));
        drop((first, second));
        models.shutdown().await;
    }

    #[tokio::test]
    async fn independent_groups_start_while_another_is_waiting_for_readiness() {
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let mut slow = dir.worker("slow", a, json!({"group":"one", "readyTimeoutSecs": 20}));
        slow["command"] = json!(["sh", "-c", "exec sleep 30"]);
        let config = LocalModelsConfig::parse(
            &json!({"workers": [slow, dir.worker("ready", b, json!({"group":"two"}))]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let pending_models = models.clone();
        let pending = tokio::spawn(async move { pending_models.acquire("slow").await });
        tokio::time::timeout(Duration::from_secs(5), async {
            while models.child_slot("slow").lock().await.is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let ready = tokio::time::timeout(Duration::from_secs(5), models.acquire("ready"))
            .await
            .expect("unrelated group was blocked")
            .unwrap();
        assert!(dir.open(b) && !pending.is_finished());
        drop(ready);
        pending.abort();
        let _ = pending.await;
        models.shutdown().await;
        assert!(!dir.open(b));
    }

    #[tokio::test]
    async fn cancelled_stop_retains_child_for_later_cleanup() {
        let dir = Fixture::new();
        let (a, b) = ("one", "two");
        let mut first = dir.worker("first", a, json!({"stopTimeoutSecs": 2}));
        let script = first["command"][2].as_str().unwrap().to_owned();
        first["command"][2] = json!(format!("trap '' INT; {script}"));
        let config = LocalModelsConfig::parse(
            &json!({"workers": [first, dir.worker("next", b, json!({}))]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        drop(models.acquire("first").await.unwrap());
        let old_pid = models
            .child_slot("first")
            .lock()
            .await
            .as_ref()
            .unwrap()
            .id();
        let clone = models.clone();
        let pending = tokio::spawn(async move { clone.acquire("next").await });
        tokio::time::sleep(Duration::from_millis(150)).await;
        pending.abort();
        let _ = pending.await;
        assert!(models.child_slot("first").lock().await.is_some());
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("first"));
        let resumed = models.acquire("first").await.unwrap();
        let new_pid = models
            .child_slot("first")
            .lock()
            .await
            .as_ref()
            .unwrap()
            .id();
        assert_ne!(
            old_pid, new_pid,
            "cancelled stop must finish before same-owner retry"
        );
        drop(resumed);
        models.shutdown().await;
        assert!(!dir.open(a) && !dir.open(b));
    }

    #[tokio::test]
    async fn changed_same_id_restarts_and_failed_readiness_remains_owned() {
        let dir = Fixture::new();
        let (a, b, missing) = ("one", "two", "three");
        let config = |workers: Vec<serde_json::Value>| {
            LocalModelsConfig::parse(&json!({"workers": workers}), dir.path())
        };
        let models =
            LocalModels::with_config(dir.client(), config(vec![dir.worker("a", a, json!({}))]));
        drop(models.acquire("a").await.unwrap());
        models.set_config(config(vec![dir.worker("a", b, json!({}))]));
        drop(models.acquire("a").await.unwrap());
        assert!(!dir.open(a) && dir.open(b));
        let mut failed = dir.worker("a", missing, json!({"readyTimeoutSecs": 1}));
        failed["command"] = json!(["sh", "-c", "exec sleep 30"]);
        models.set_config(config(vec![failed]));
        assert!(models.acquire("a").await.is_err());
        assert!(!dir.open(b));
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("a"));
        assert!(models.child_slot("a").lock().await.is_some());
        models.set_config(config(vec![]));
        models.shutdown().await;
        assert!(models.child_slot("a").lock().await.is_none());
        assert!(models.active(DEFAULT_GROUP).is_none());
    }

    #[tokio::test]
    async fn removed_systemd_owner_survives_failed_stop_until_retry() {
        const CHILD: &str = "QT_TEST_LOCAL_MODELS_SYSTEMD_CHILD";
        if std::env::var_os(CHILD).is_none() {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join("systemctl");
            std::fs::write(
                &script,
                r#"#!/bin/sh
[ "$1" = --user ] && shift
printf '%s %s\n' "$1" "$2" >> "$QT_TEST_SYSTEMD_LOG"
if [ "$1" = stop ] && [ ! -f "$QT_TEST_SYSTEMD_FAIL_MARKER" ]; then
  : > "$QT_TEST_SYSTEMD_FAIL_MARKER"
  exit 1
fi
[ "$1" = show ] && printf 'active\n'
exit 0
"#,
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "local_models::tests::removed_systemd_owner_survives_failed_stop_until_retry",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("PATH", dir.path())
                .env("QT_TEST_SYSTEMD_LOG", dir.path().join("calls"))
                .env("QT_TEST_SYSTEMD_FAIL_MARKER", dir.path().join("failed"))
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            let calls = std::fs::read_to_string(dir.path().join("calls")).unwrap();
            assert_eq!(
                calls.lines().collect::<Vec<_>>(),
                [
                    "start a.service",
                    "stop a.service",
                    "stop a.service",
                    "start b.service",
                    "stop b.service"
                ]
            );
            return;
        }
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .await;
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let config = |id: &str| {
            LocalModelsConfig::parse(
                &json!({"workers": [{"id":id, "kind":"systemd", "unit":format!("{id}.service"), "port":port, "models":[id]}]}),
                dir.path(),
            )
        };
        let models = LocalModels::with_config(reqwest::Client::new(), config("a"));
        drop(models.acquire("a").await.unwrap());
        models.set_config(LocalModelsConfig::default());
        models.shutdown().await;
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("a"));
        models.set_config(config("b"));
        drop(models.acquire("b").await.unwrap());
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("b"));
        models.set_config(LocalModelsConfig::default());
        models.shutdown().await;
        assert!(models.active(DEFAULT_GROUP).is_none());
        server.abort();
    }

    #[tokio::test]
    async fn mixed_attach_and_managed_group_fails_closed() {
        let dir = Fixture::new();
        let port = "single";
        let config = LocalModelsConfig::parse(
            &json!({"workers": [
                {"id":"external", "kind":"attach", "baseUrl":"http://127.0.0.1:12345", "models":["external-model"]},
                dir.worker("managed", port, json!({}))
            ]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let err = models
            .acquire("managed")
            .await
            .err()
            .expect("mixed group must be refused");
        assert!(
            err.to_string().contains("mixes externally managed"),
            "{err}"
        );
        assert!(!dir.open(port));
        models.shutdown().await;
    }

    #[tokio::test]
    async fn exited_worker_fails_fast() {
        let dir = Fixture::new();
        let config = LocalModelsConfig::parse(
            &json!({"workers": [{"id": "x", "kind": "process", "command": ["sh", "-c", "exit 3"],
                "baseUrl": "http://exit.test", "models": ["m"]}]}),
            dir.path(),
        );
        let models = LocalModels::with_config(dir.client(), config);
        let started = Instant::now();
        let error = models.acquire("x").await.err().unwrap().to_string();
        assert!(error.contains("exited"), "{error}");
        assert!(error.contains("x.log"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!models.busy());
    }

    #[tokio::test]
    async fn unknown_worker_is_an_error() {
        let models = LocalModels::default();
        assert!(models.acquire("nope").await.is_err());
    }
}
