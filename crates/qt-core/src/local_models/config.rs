//! `settings.localModels.workers`: local inference servers qt supervises.
//!
//! A worker is one OpenAI-compatible server process (Strata, llama.cpp's
//! `llama-server`, stable-diffusion.cpp's `sd-server`, a Python speech
//! server, ...) together with the models it serves and the API paths it
//! owns. Workers that share an exclusive group (the GPU, by default) never
//! run at the same time; see [`super::LocalModels`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value};

/// Default exclusive group: one GPU, one worker at a time.
pub const DEFAULT_GROUP: &str = "gpu";
/// Strata's terminal installer puts `strata` here (Plex verified path).
pub const STRATA_USER_BIN: &str = ".local/bin/strata";
pub const DEFAULT_STRATA_PORT: u16 = 18085;
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(600);
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(70);
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 3_600_000;
pub const DEFAULT_CONTEXT_WINDOW: u64 = 131_072;
pub const DEFAULT_MAX_TOKENS: u64 = 16_384;

/// Paths that the default (text) worker serves when no worker claims them.
pub const TEXT_PATHS: [&str; 5] = [
    "/v1/chat/completions",
    "/v1/completions",
    "/v1/responses",
    "/v1/messages",
    "/v1/embeddings",
];

/// Parsed `localModels` settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalModelsConfig {
    pub workers: Vec<WorkerConfig>,
    /// Problems found while parsing (the offending worker is skipped).
    pub diagnostics: Vec<String>,
}

/// How a worker is started and stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    /// Already running elsewhere; qt never starts or stops it.
    Attach,
    /// A child process qt spawns (in its own process group on Unix).
    Process {
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        env: BTreeMap<String, String>,
    },
    /// A systemd unit (`systemctl [--user] start|stop`).
    Systemd { unit: String, user: bool },
}

impl Launch {
    pub fn is_managed(&self) -> bool {
        !matches!(self, Self::Attach)
    }
}

/// What the gateway sends upstream as `model`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Upstream {
    /// The public id unchanged.
    #[default]
    Same,
    /// A different id (Strata's pack name, for example).
    Rename(String),
    /// Remove the field (stable-diffusion.cpp rejects unknown models).
    Strip,
}

/// One model served by a worker.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalModel {
    /// Public id: `local/<id>` in qt, `model` on the HTTP API.
    pub id: String,
    pub name: String,
    pub upstream: Upstream,
    pub input: Vec<String>,
    pub output: Vec<String>,
    pub context_window: u64,
    pub max_tokens: u64,
    pub reasoning: bool,
    /// Used when a request for one of the worker's paths names no model.
    pub default: bool,
    /// Fields added to JSON requests when absent (`setdefault`).
    pub request_defaults: Map<String, Value>,
    /// Additional names accepted for this model (`Qwen/Qwen3-TTS-...`).
    pub aliases: Vec<String>,
}

impl LocalModel {
    pub fn outputs_text(&self) -> bool {
        self.output.iter().any(|o| o == "text")
    }

    pub fn outputs_image(&self) -> bool {
        self.output.iter().any(|o| o == "image")
    }

    /// Image-only output: generation through `/v1/images/*`.
    pub fn image_generation(&self) -> bool {
        self.outputs_image() && !self.outputs_text()
    }

    /// The `model` value sent upstream; `None` removes it.
    pub fn upstream_id(&self) -> Option<&str> {
        match &self.upstream {
            Upstream::Same => Some(&self.id),
            Upstream::Rename(id) => Some(id),
            Upstream::Strip => None,
        }
    }

    pub fn answers_to(&self, name: &str) -> bool {
        self.id == name || self.aliases.iter().any(|a| a == name)
    }
}

/// One supervised inference server.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerConfig {
    pub id: String,
    pub kind: String,
    pub launch: Launch,
    /// Server origin without `/v1` (`http://127.0.0.1:18085`).
    pub base_url: String,
    /// Polled until it answers 200 after a start.
    pub ready_path: String,
    pub ready_timeout: Duration,
    pub stop_timeout: Duration,
    pub request_timeout_ms: u64,
    /// `None` when the worker may run beside any other.
    pub group: Option<String>,
    /// API path prefixes this worker owns (`/v1/images/`); empty means the
    /// text paths when this is the default text worker.
    pub paths: Vec<String>,
    pub models: Vec<LocalModel>,
    pub api_key: Option<String>,
    /// Chat-completions compat overrides for qt's own requests.
    pub compat: Map<String, Value>,
    /// Log file for a spawned process's stdout and stderr.
    pub log: Option<PathBuf>,
}

impl WorkerConfig {
    pub fn model(&self, name: &str) -> Option<&LocalModel> {
        self.models.iter().find(|m| m.answers_to(name))
    }

    pub fn default_model(&self) -> Option<&LocalModel> {
        self.models
            .iter()
            .find(|m| m.default)
            .or_else(|| self.models.first())
    }

    /// Whether this worker explicitly claims `path`; returns the prefix length.
    pub fn claims(&self, path: &str) -> Option<usize> {
        self.paths
            .iter()
            .filter(|p| path_matches(path, p))
            .map(String::len)
            .max()
    }

    pub fn serves_text(&self) -> bool {
        self.models.iter().any(LocalModel::outputs_text)
    }
}

fn path_matches(path: &str, prefix: &str) -> bool {
    if prefix.ends_with('/') {
        path.starts_with(prefix)
    } else {
        path == prefix || path.starts_with(&format!("{prefix}/"))
    }
}

impl LocalModelsConfig {
    /// Parse `settings.localModels`; a missing value is an empty config.
    pub fn from_settings(settings: &Map<String, Value>, home: &std::path::Path) -> Self {
        match settings.get("localModels") {
            Some(value) => Self::parse(value, home),
            None => Self::default(),
        }
    }

    pub fn parse(value: &Value, home: &std::path::Path) -> Self {
        let mut config = Self::default();
        let Some(workers) = value.get("workers") else {
            return config;
        };
        let Some(workers) = workers.as_array() else {
            config
                .diagnostics
                .push("localModels.workers must be an array".into());
            return config;
        };
        for (index, raw) in workers.iter().enumerate() {
            match parse_worker(raw, home) {
                Ok(Some(worker)) => {
                    if config.workers.iter().any(|w| w.id == worker.id) {
                        config.diagnostics.push(format!(
                            "localModels.workers[{index}]: duplicate worker id '{}'",
                            worker.id
                        ));
                        continue;
                    }
                    config.workers.push(worker);
                }
                Ok(None) => {}
                Err(error) => config
                    .diagnostics
                    .push(format!("localModels.workers[{index}]: {error}")),
            }
        }
        let mut seen = std::collections::HashSet::new();
        for worker in &config.workers {
            for model in &worker.models {
                if !seen.insert(model.id.clone()) {
                    config.diagnostics.push(format!(
                        "localModels: model '{}' is served by more than one worker; the first wins",
                        model.id
                    ));
                }
            }
        }
        config
    }

    pub fn worker(&self, id: &str) -> Option<&WorkerConfig> {
        self.workers.iter().find(|w| w.id == id)
    }

    /// The worker and model answering to `name` (first worker wins).
    pub fn find_model(&self, name: &str) -> Option<(&WorkerConfig, &LocalModel)> {
        self.workers
            .iter()
            .find_map(|w| w.model(name).map(|m| (w, m)))
    }

    /// The worker that owns `path` when the request names no model: the
    /// longest explicit claim, else the first text worker for the text
    /// paths.
    pub fn worker_for_path(&self, path: &str) -> Option<&WorkerConfig> {
        let claimed = self
            .workers
            .iter()
            .filter_map(|w| w.claims(path).map(|len| (len, w)))
            // The first worker wins a tie (`max_by_key` keeps the last).
            .fold(
                None::<(usize, &WorkerConfig)>,
                |best, (len, w)| match best {
                    Some((best_len, _)) if best_len >= len => best,
                    _ => Some((len, w)),
                },
            )
            .map(|(_, w)| w);
        claimed.or_else(|| {
            let text_path = TEXT_PATHS.iter().any(|p| path_matches(path, p));
            if !text_path {
                return None;
            }
            self.workers
                .iter()
                .filter(|w| w.serves_text() && w.paths.is_empty())
                .find(|w| w.models.iter().any(|m| m.default))
                .or_else(|| {
                    self.workers
                        .iter()
                        .find(|w| w.serves_text() && w.paths.is_empty())
                })
        })
    }

    /// Whether `worker` may serve `path`.
    pub fn worker_accepts(&self, worker: &WorkerConfig, path: &str) -> bool {
        if worker.claims(path).is_some() {
            return true;
        }
        if !worker.paths.is_empty() {
            return false;
        }
        // Text workers serve any path no other worker claims.
        !self
            .workers
            .iter()
            .any(|w| w.id != worker.id && w.claims(path).is_some())
    }
}

fn str_field(raw: &Value, key: &str) -> Option<String> {
    raw.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn u64_field(raw: &Value, key: &str) -> Result<Option<u64>, String> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-negative integer")),
    }
}

fn strings(raw: &Value, key: &str) -> Result<Vec<String>, String> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{key} must be an array of strings"))
            })
            .collect(),
        Some(_) => Err(format!("{key} must be an array of strings")),
    }
}

fn env_map(raw: &Value) -> Result<BTreeMap<String, String>, String> {
    match raw.get("env") {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => Ok((k.clone(), s.clone())),
                Value::Number(n) => Ok((k.clone(), n.to_string())),
                Value::Bool(b) => Ok((k.clone(), b.to_string())),
                _ => Err(format!("env.{k} must be a string")),
            })
            .collect(),
        Some(_) => Err("env must be an object".into()),
    }
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    }
}

fn strata_program(raw: &Value) -> String {
    if let Some(program) = str_field(raw, "binary").or_else(|| str_field(raw, "strata")) {
        return expand_home(&program).to_string_lossy().into_owned();
    }
    dirs::home_dir()
        .map(|h| h.join(STRATA_USER_BIN))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "strata".into())
}

/// `strata serve` arguments (the invocation verified on Plex with Strata
/// terminal 0.2.34 / engine 0.1.84).
pub fn strata_args(
    profile: Option<&str>,
    host: &str,
    port: u16,
    parallel: u64,
    offline: bool,
    shutdown_timeout: u64,
    extra: &[String],
) -> Vec<String> {
    let mut args = vec!["serve".to_string()];
    if let Some(profile) = profile {
        args.push("--profile".into());
        args.push(expand_home(profile).to_string_lossy().into_owned());
    }
    args.extend([
        "--host".into(),
        host.into(),
        "--port".into(),
        port.to_string(),
        "--parallel".into(),
        parallel.to_string(),
    ]);
    if offline {
        args.push("--offline".into());
    }
    args.push("--shutdown-timeout".into());
    args.push(shutdown_timeout.to_string());
    args.extend(extra.iter().cloned());
    args
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter()
        .any(|a| a == flag || a.starts_with(&format!("{flag}=")))
}

fn parse_worker(raw: &Value, home: &std::path::Path) -> Result<Option<WorkerConfig>, String> {
    if !raw.is_object() {
        return Err("worker must be an object".into());
    }
    if raw.get("enabled").and_then(Value::as_bool) == Some(false) {
        return Ok(None);
    }
    let id = str_field(raw, "id").ok_or("id is required")?;
    if id.contains('/') || id.chars().any(char::is_whitespace) {
        return Err(format!("id '{id}' must not contain '/' or whitespace"));
    }
    let kind = str_field(raw, "kind")
        .unwrap_or_else(|| "attach".into())
        .to_ascii_lowercase();
    let host = str_field(raw, "host").unwrap_or_else(|| "127.0.0.1".into());
    let port = u64_field(raw, "port")?
        .map(|p| u16::try_from(p).map_err(|_| "port must be at most 65535".to_string()))
        .transpose()?;
    let extra_args = strings(raw, "args")?;
    let env = env_map(raw)?;
    let cwd = str_field(raw, "cwd").map(|c| expand_home(&c));
    let mut ready_path = str_field(raw, "readyPath").unwrap_or_else(|| "/v1/models".into());
    if !ready_path.starts_with('/') {
        ready_path.insert(0, '/');
    }

    let (launch, default_port) = match kind.as_str() {
        "strata" => {
            let profile = str_field(raw, "profile");
            if profile.is_none() && extra_args.is_empty() {
                return Err("strata workers need a profile (or explicit args)".into());
            }
            let port = port.unwrap_or(DEFAULT_STRATA_PORT);
            let args = strata_args(
                profile.as_deref(),
                &host,
                port,
                u64_field(raw, "parallel")?.unwrap_or(1),
                raw.get("offline").and_then(Value::as_bool).unwrap_or(true),
                u64_field(raw, "shutdownTimeoutSecs")?.unwrap_or(15),
                &extra_args,
            );
            (
                Launch::Process {
                    program: strata_program(raw),
                    args,
                    cwd,
                    env,
                },
                Some(port),
            )
        }
        "llama-server" | "llama.cpp" | "llamacpp" => {
            let program = str_field(raw, "binary")
                .map(|b| expand_home(&b).to_string_lossy().into_owned())
                .unwrap_or_else(|| "llama-server".into());
            let port = port.unwrap_or(8081);
            let mut args = extra_args;
            if !has_flag(&args, "--host") {
                args.extend(["--host".into(), host.clone()]);
            }
            if !has_flag(&args, "--port") {
                args.extend(["--port".into(), port.to_string()]);
            }
            (
                Launch::Process {
                    program,
                    args,
                    cwd,
                    env,
                },
                Some(port),
            )
        }
        "process" | "command" => {
            let command = strings(raw, "command")?;
            let Some((program, args)) = command.split_first() else {
                return Err("process workers need a non-empty command array".into());
            };
            let mut args = args.to_vec();
            args.extend(extra_args);
            (
                Launch::Process {
                    program: expand_home(program).to_string_lossy().into_owned(),
                    args,
                    cwd,
                    env,
                },
                port,
            )
        }
        "systemd" => {
            let unit = str_field(raw, "unit").ok_or("systemd workers need a unit")?;
            let user = raw.get("user").and_then(Value::as_bool).unwrap_or(true);
            (Launch::Systemd { unit, user }, port)
        }
        "attach" | "external" | "openai-compatible" => (Launch::Attach, port),
        other => {
            return Err(format!(
                "kind '{other}' must be strata, llama-server, process, systemd or attach"
            ));
        }
    };
    let base_url = match str_field(raw, "baseUrl") {
        Some(url) => url
            .trim_end_matches('/')
            .trim_end_matches("/v1")
            .to_string(),
        None => match default_port {
            Some(port) => format!("http://{host}:{port}"),
            None => return Err("baseUrl (or port) is required".into()),
        },
    };
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err(format!("baseUrl '{base_url}' must be an http(s) URL"));
    }

    let group = match raw.get("exclusive") {
        Some(Value::Bool(false)) => None,
        _ => Some(str_field(raw, "group").unwrap_or_else(|| DEFAULT_GROUP.into())),
    };
    let mut paths = strings(raw, "paths")?;
    for path in &mut paths {
        if !path.starts_with('/') {
            path.insert(0, '/');
        }
    }
    let models = match raw.get("models") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|m| parse_model(m, kind == "strata"))
            .collect::<Result<Vec<_>, _>>()?,
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err("models must be an array".into()),
    };
    if models.is_empty() {
        return Err("at least one model is required".into());
    }
    let compat = raw
        .get("compat")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let log = match str_field(raw, "log") {
        Some(path) => Some(expand_home(&path)),
        None => Some(home.join("local-models").join(format!("{id}.log"))),
    };
    let secs = |key: &str, default: Duration| -> Result<Duration, String> {
        Ok(u64_field(raw, key)?
            .map(|s| Duration::from_secs(s.max(1)))
            .unwrap_or(default))
    };
    Ok(Some(WorkerConfig {
        launch,
        base_url,
        ready_path,
        ready_timeout: secs("readyTimeoutSecs", DEFAULT_READY_TIMEOUT)?,
        stop_timeout: secs("stopTimeoutSecs", DEFAULT_STOP_TIMEOUT)?,
        request_timeout_ms: u64_field(raw, "requestTimeoutSecs")?
            .map(|s| s.max(1) * 1000)
            .unwrap_or(DEFAULT_REQUEST_TIMEOUT_MS),
        group,
        paths,
        models,
        api_key: str_field(raw, "apiKey"),
        compat,
        log,
        id,
        kind,
    }))
}

fn parse_model(raw: &Value, strata: bool) -> Result<LocalModel, String> {
    if let Some(id) = raw.as_str() {
        return Ok(LocalModel {
            id: id.to_string(),
            input: vec!["text".into()],
            output: vec!["text".into()],
            context_window: DEFAULT_CONTEXT_WINDOW,
            max_tokens: DEFAULT_MAX_TOKENS,
            reasoning: strata,
            ..LocalModel::default()
        });
    }
    if !raw.is_object() {
        return Err("each model must be a string or an object".into());
    }
    let id = str_field(raw, "id").ok_or("model id is required")?;
    let upstream = match raw.get("upstream") {
        None => Upstream::Same,
        Some(Value::Null) => Upstream::Strip,
        Some(Value::String(s)) if s.trim().is_empty() || s == &id => Upstream::Same,
        Some(Value::String(s)) => Upstream::Rename(s.clone()),
        Some(_) => return Err(format!("model '{id}': upstream must be a string or null")),
    };
    let mut input = strings(raw, "input")?;
    if input.is_empty() {
        input.push("text".into());
    }
    let mut output = strings(raw, "output")?;
    if output.is_empty() {
        output.push("text".into());
    }
    let context_window = u64_field(raw, "contextWindow")?.unwrap_or(DEFAULT_CONTEXT_WINDOW);
    let request_defaults = match raw.get("requestDefaults") {
        Some(Value::Object(map)) => map.clone(),
        None | Some(Value::Null) => Map::new(),
        Some(_) => return Err(format!("model '{id}': requestDefaults must be an object")),
    };
    Ok(LocalModel {
        name: str_field(raw, "name").unwrap_or_default(),
        upstream,
        input,
        output,
        context_window,
        max_tokens: u64_field(raw, "maxTokens")?.unwrap_or(DEFAULT_MAX_TOKENS.min(context_window)),
        reasoning: raw
            .get("reasoning")
            .and_then(Value::as_bool)
            .unwrap_or(strata),
        default: raw.get("default").and_then(Value::as_bool).unwrap_or(false),
        request_defaults,
        aliases: strings(raw, "aliases")?,
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plex() -> LocalModelsConfig {
        LocalModelsConfig::parse(
            &json!({"workers": [
                {"id": "text", "kind": "llama-server", "binary": "/opt/llama-server",
                 "args": ["--models-preset", "models.ini", "--models-max", "1"], "port": 18081,
                 "models": [{"id": "qwen4", "default": true, "input": ["text", "image"]},
                            "qwen4-abliterated"]},
                {"id": "strata", "kind": "strata", "profile": "/srv/strata-profile.json",
                 "binary": "/opt/strata",
                 "models": [{"id": "qwen4-strata-experimental",
                             "upstream": "qwen4-35b-a3b-gsq-rco-iq3_s"}]},
                {"id": "image", "kind": "process", "command": ["/opt/sd-server", "--listen-port", "18082"],
                 "port": 18082, "paths": ["/v1/images/", "/sdapi/"],
                 "models": [{"id": "flux3-klein", "upstream": null, "input": ["text", "image"],
                             "output": ["image"], "requestDefaults": {"size": "1024x1024"}}]},
                {"id": "speech", "kind": "systemd", "unit": "ai-stack-tts.service", "port": 18083,
                 "paths": ["/v1/audio/speech"],
                 "models": [{"id": "qwen3-tts-1.7b", "output": ["audio"],
                             "aliases": ["Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice"]}]},
                {"id": "voxcpm", "kind": "systemd", "unit": "ai-stack-voxcpm.service", "port": 18084,
                 "paths": ["/v1/audio/speech"], "models": [{"id": "voxcpm2", "output": ["audio"]}]}
            ]}),
            std::path::Path::new("/home/q/.qt"),
        )
    }

    #[test]
    fn parses_plex_layout() {
        let config = plex();
        assert!(config.diagnostics.is_empty(), "{:?}", config.diagnostics);
        assert_eq!(config.workers.len(), 5);
        let strata = config.worker("strata").unwrap();
        assert_eq!(strata.base_url, "http://127.0.0.1:18085");
        let Launch::Process { program, args, .. } = &strata.launch else {
            panic!("strata is a process")
        };
        assert_eq!(program, "/opt/strata");
        assert_eq!(
            args.join(" "),
            "serve --profile /srv/strata-profile.json --host 127.0.0.1 --port 18085 --parallel 1 --offline --shutdown-timeout 15"
        );
        assert!(strata.models[0].reasoning);
        assert_eq!(
            strata.models[0].upstream_id(),
            Some("qwen4-35b-a3b-gsq-rco-iq3_s")
        );
        let text = config.worker("text").unwrap();
        let Launch::Process { args, .. } = &text.launch else {
            panic!("llama-server is a process")
        };
        assert!(args.ends_with(&[
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            "18081".into()
        ]));
        assert_eq!(text.group.as_deref(), Some(DEFAULT_GROUP));
        let image = config.worker("image").unwrap();
        assert_eq!(image.models[0].upstream_id(), None);
        assert!(image.models[0].image_generation());
        assert_eq!(
            config.worker("speech").unwrap().launch,
            Launch::Systemd {
                unit: "ai-stack-tts.service".into(),
                user: true
            }
        );
        assert_eq!(
            text.log.as_deref(),
            Some(std::path::Path::new("/home/q/.qt/local-models/text.log"))
        );
    }

    #[test]
    fn routes_paths_and_models() {
        let config = plex();
        let id = |p: &str| config.worker_for_path(p).map(|w| w.id.as_str());
        assert_eq!(id("/v1/chat/completions"), Some("text"));
        assert_eq!(id("/v1/images/generations"), Some("image"));
        assert_eq!(id("/sdapi/v1/txt2img"), Some("image"));
        assert_eq!(id("/v1/audio/speech"), Some("speech"));
        assert_eq!(id("/v1/unknown"), None);
        let (worker, model) = config
            .find_model("Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice")
            .unwrap();
        assert_eq!(
            (worker.id.as_str(), model.id.as_str()),
            ("speech", "qwen3-tts-1.7b")
        );
        let strata = config.worker("strata").unwrap();
        assert!(config.worker_accepts(strata, "/v1/chat/completions"));
        assert!(!config.worker_accepts(strata, "/v1/images/generations"));
        let voxcpm = config.worker("voxcpm").unwrap();
        assert!(config.worker_accepts(voxcpm, "/v1/audio/speech"));
        assert!(!config.worker_accepts(voxcpm, "/v1/chat/completions"));
    }

    #[test]
    fn reports_invalid_workers() {
        let config = LocalModelsConfig::parse(
            &json!({"workers": [
                {"id": "a", "kind": "strata", "models": ["m"]},
                {"id": "b", "kind": "attach", "models": ["m"]},
                {"id": "c", "kind": "warp", "port": 1, "models": ["m"]},
                {"id": "d", "kind": "attach", "baseUrl": "http://x:1/v1", "models": []},
                {"id": "e", "kind": "attach", "baseUrl": "http://x:1/v1", "models": ["m"]},
                {"id": "e", "kind": "attach", "baseUrl": "http://y:1", "models": ["n"]},
                {"id": "off", "enabled": false}
            ]}),
            std::path::Path::new("/h"),
        );
        assert_eq!(config.workers.len(), 1);
        assert_eq!(config.workers[0].base_url, "http://x:1");
        assert_eq!(config.workers[0].launch, Launch::Attach);
        let text = config.diagnostics.join("\n");
        assert!(
            text.contains("[0]: strata workers need a profile"),
            "{text}"
        );
        assert!(
            text.contains("[1]: baseUrl (or port) is required"),
            "{text}"
        );
        assert!(text.contains("[2]: kind 'warp'"), "{text}");
        assert!(text.contains("[3]: at least one model"), "{text}");
        assert!(text.contains("[5]: duplicate worker id 'e'"), "{text}");
    }

    #[test]
    fn non_exclusive_workers_have_no_group() {
        let config = LocalModelsConfig::parse(
            &json!({"workers": [{"id": "cpu", "port": 9000, "exclusive": false, "models": ["m"]}]}),
            std::path::Path::new("/h"),
        );
        assert_eq!(config.workers[0].group, None);
    }
}
