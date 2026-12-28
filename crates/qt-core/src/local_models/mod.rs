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

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use tokio::process::{Child, Command};
use tokio::sync::OwnedMutexGuard;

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

struct Inner {
    http: reqwest::Client,
    config: RwLock<Arc<LocalModelsConfig>>,
    groups: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Worker currently owning each exclusive group.
    active: Mutex<HashMap<String, String>>,
    children: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Child>>>>>,
}

impl std::fmt::Debug for LocalModels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalModels")
            .field("workers", &self.config().workers.len())
            .finish()
    }
}

/// A reserved, ready worker. The exclusive group is released on drop.
pub struct Lease {
    worker: Arc<WorkerConfig>,
    _guard: Option<OwnedMutexGuard<()>>,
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
            .get(group)
            .cloned()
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
                    .get(w.group.as_deref().unwrap_or(&ungrouped_key(&w.id)))
                    .is_some_and(|a| a == &w.id),
                managed: w.launch.is_managed(),
                models: w.models.iter().map(|m| m.id.clone()).collect(),
            })
            .collect()
    }

    /// Reserve `worker`'s group, stop the group's other workers, start the
    /// worker and wait until it answers its ready path.
    pub async fn acquire(&self, worker: &str) -> Result<Lease> {
        let config = self.config();
        let worker = Arc::new(
            config
                .worker(worker)
                .cloned()
                .ok_or_else(|| anyhow!("Unknown local model worker '{worker}'"))?,
        );
        let guard = match &worker.group {
            Some(group) => Some(self.group(group).lock_owned().await),
            None => None,
        };
        let key = worker
            .group
            .clone()
            .unwrap_or_else(|| ungrouped_key(&worker.id));
        if worker.group.is_some() && self.active(&key).as_deref() != Some(worker.id.as_str()) {
            self.inner
                .active
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&key);
            for other in config
                .workers
                .iter()
                .filter(|w| w.id != worker.id && w.group == worker.group)
            {
                self.stop_worker(other).await?;
            }
            tracing::info!(target: "qt_core::local_models", worker = %worker.id, "switching_backend");
        }
        self.start_worker(&worker).await?;
        self.wait_ready(&worker).await?;
        self.inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key, worker.id.clone());
        Ok(Lease {
            worker,
            _guard: guard,
        })
    }

    async fn start_worker(&self, worker: &WorkerConfig) -> Result<()> {
        match &worker.launch {
            Launch::Attach => Ok(()),
            Launch::Systemd { unit, user } => systemctl(*user, &["start", unit]).await.map(|_| ()),
            Launch::Process {
                program,
                args,
                cwd,
                env,
            } => {
                let slot = self.child_slot(&worker.id);
                let mut child = slot.lock().await;
                if let Some(running) = child.as_mut()
                    && matches!(running.try_wait(), Ok(None))
                {
                    return Ok(());
                }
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
                command.process_group(0);
                tracing::info!(target: "qt_core::local_models", worker = %worker.id, %program, ?args, "start_worker");
                let spawned = command.spawn().with_context(|| {
                    format!(
                        "Cannot start local model worker '{}' ({program})",
                        worker.id
                    )
                })?;
                *child = Some(spawned);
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
            if let Ok(response) = request.send().await
                && response.status().is_success()
            {
                return Ok(());
            }
            self.check_alive(worker).await?;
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
                let child = slot.lock().await.take();
                if let Some(child) = child {
                    stop_child(&worker.id, child, worker.stop_timeout).await;
                }
                Ok(())
            }
        }
    }

    /// Stop every managed worker (server shutdown, app exit).
    pub async fn shutdown(&self) {
        let config = self.config();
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
            if let Some(child) = slot.lock().await.take() {
                stop_child(&id, child, config::DEFAULT_STOP_TIMEOUT).await;
            }
        }
        self.inner
            .active
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

fn ungrouped_key(worker: &str) -> String {
    format!("worker:{worker}")
}

fn log_hint(worker: &WorkerConfig) -> String {
    match (&worker.launch, &worker.log) {
        (Launch::Process { .. }, Some(log)) => format!("; see {}", log.display()),
        _ => String::new(),
    }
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
async fn stop_child(id: &str, mut child: Child, timeout: Duration) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    tracing::info!(target: "qt_core::local_models", worker = %id, "stop_worker");
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: plain signal delivery to the group created at spawn.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGINT);
        }
        if tokio::time::timeout(timeout, child.wait()).await.is_ok() {
            return;
        }
        // SAFETY: as above.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = timeout;
    let _ = child.start_kill();
    let _ = child.wait().await;
}

async fn systemctl(user: bool, args: &[&str]) -> Result<String> {
    let mut command = Command::new("systemctl");
    if user {
        command.arg("--user");
    }
    let output = command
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

    /// A tiny HTTP server in a shell process: answers every request 200.
    fn shell_worker(id: &str, port: u16, extra: serde_json::Value) -> serde_json::Value {
        let script = format!(
            "exec python3 -c 'import http.server as h\nclass H(h.BaseHTTPRequestHandler):\n  def do_GET(s):\n    s.send_response(200); s.end_headers(); s.wfile.write(b\"{{}}\")\n  def log_message(s,*a): pass\nh.HTTPServer((\"127.0.0.1\",{port}),H).serve_forever()'"
        );
        let mut worker = json!({
            "id": id, "kind": "process", "command": ["sh", "-c", script], "port": port,
            "readyTimeoutSecs": 20, "stopTimeoutSecs": 5, "models": [format!("{id}-model")]
        });
        if let (Some(w), Some(e)) = (worker.as_object_mut(), extra.as_object()) {
            w.extend(e.clone());
        }
        worker
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn port_open(port: u16) -> bool {
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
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
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (free_port(), free_port());
        let config = LocalModelsConfig::parse(
            &json!({"workers": [shell_worker("a", a, json!({})), shell_worker("b", b, json!({}))]}),
            dir.path(),
        );
        assert!(config.diagnostics.is_empty(), "{:?}", config.diagnostics);
        let models = LocalModels::with_config(reqwest::Client::new(), config);

        let lease = models.acquire("a").await.unwrap();
        assert!(port_open(a));
        assert!(models.busy());
        assert_eq!(models.active(DEFAULT_GROUP).as_deref(), Some("a"));
        drop(lease);
        assert!(!models.busy());

        let lease = models.acquire("b").await.unwrap();
        assert_eq!(lease.worker().id, "b");
        assert!(port_open(b));
        assert!(!port_open(a), "switching stops the group's other worker");
        drop(lease);

        models.shutdown().await;
        assert!(!port_open(b));
        assert!(dir.path().join("local-models/a.log").exists());
    }

    #[tokio::test]
    async fn exited_worker_fails_fast() {
        let dir = tempfile::tempdir().unwrap();
        let config = LocalModelsConfig::parse(
            &json!({"workers": [{"id": "x", "kind": "process", "command": ["sh", "-c", "exit 3"],
                "port": free_port(), "models": ["m"]}]}),
            dir.path(),
        );
        let models = LocalModels::with_config(reqwest::Client::new(), config);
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
