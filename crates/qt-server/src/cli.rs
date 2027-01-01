//! `qt-cli serve` / `qt --headless`: flag parsing and the process entry.

use std::path::Path;

use qt_core::config::AgentHome;
use qt_runtime::cli_args::{self, Severity};
use qt_runtime::{RunMode, Runtime};

use crate::config::ServerConfig;

pub const USAGE: &str = "\
Usage: qt-cli serve [options] [runtime options]

Run qt headless as a web server: the local model gateway (/v1/*) for the
localModels workers (Strata, llama.cpp, image and speech servers) and the
agent task API (/run, /stream, /sessions, /usage). Settings come from
`server` and `localModels` in settings.json; flags override them.

Options:
  --host <addr>              Listen address (default 127.0.0.1)
  --port <n>                 Listen port (default 4000)
  --server-api-key <key>     Require this key (Authorization: Bearer or X-Api-Key);
                             also QT_SERVER_API_KEY
  --api-key <key>            Alias for --server-api-key in server mode only
  --provider-api-key <key>   Upstream model credential, used with --model
  --allow-unauthenticated    Allow a non-loopback address without a key
  --upstream <url>           Proxy /v1 requests no local worker serves to <url>
  --cors                     Send Access-Control-Allow-Origin: *
  --no-agent                 Serve only the model gateway
  --no-gateway               Serve only the agent API
  --agent-model <model>      Default model for tasks (provider/id or local id)
  --cwd <dir>                Working directory for tasks (default: current)
  -h, --help                 Show this help

Runtime options (--model, --provider, --thinking, --tools, --no-extensions,
--session-dir, --offline, ...) are those of qt-cli.
";

/// Server flag overrides, and the remaining runtime flags.
#[derive(Debug, Default, PartialEq)]
pub struct ServeArgs {
    pub help: bool,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub api_key: Option<String>,
    pub allow_unauthenticated: bool,
    pub upstream: Option<String>,
    pub cors: bool,
    pub no_agent: bool,
    pub no_gateway: bool,
    pub agent_model: Option<String>,
    pub cwd: Option<String>,
    pub rest: Vec<String>,
}

pub fn parse(args: &[String]) -> Result<ServeArgs, String> {
    let mut out = ServeArgs::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match flag {
            "-h" | "--help" => out.help = true,
            "--host" => out.host = Some(value(flag)?),
            "--port" => {
                let raw = value(flag)?;
                out.port = Some(raw.parse().map_err(|_| format!("invalid --port '{raw}'"))?);
            }
            "--server-api-key" | "--api-key" => {
                let key = value(flag)?;
                if key.trim().is_empty() || key.trim() != key || key.starts_with("--") {
                    return Err(format!(
                        "{flag} requires a non-empty server key without surrounding whitespace"
                    ));
                }
                if out.api_key.replace(key).is_some() {
                    return Err("Specify only one server API key. Use --provider-api-key for the upstream model.".into());
                }
            }
            "--provider-api-key" => {
                let key = value(flag)?;
                if key.trim().is_empty() || key.starts_with("--") {
                    return Err("--provider-api-key requires an upstream model key".into());
                }
                out.rest.push(format!("--api-key={key}"));
            }
            "--allow-unauthenticated" => out.allow_unauthenticated = true,
            "--upstream" => out.upstream = Some(value(flag)?.trim_end_matches('/').to_string()),
            "--cors" => out.cors = true,
            "--no-agent" => out.no_agent = true,
            "--no-gateway" => out.no_gateway = true,
            "--agent-model" => out.agent_model = Some(value(flag)?),
            "--cwd" => out.cwd = Some(value(flag)?),
            _ => out.rest.push(arg.clone()),
        }
    }
    if out.no_agent && out.no_gateway {
        return Err("--no-agent and --no-gateway leave nothing to serve".into());
    }
    Ok(out)
}

impl ServeArgs {
    pub fn apply(&self, config: &mut ServerConfig) {
        if let Some(host) = &self.host {
            config.host = host.clone();
        }
        if let Some(port) = self.port {
            config.port = port;
        }
        if let Some(key) = &self.api_key {
            config.api_key = Some(key.clone());
        }
        config.allow_unauthenticated |= self.allow_unauthenticated;
        if let Some(upstream) = &self.upstream {
            config.upstream_url = Some(upstream.clone());
        }
        config.cors |= self.cors;
        if self.no_agent {
            config.agent.enabled = false;
        }
        if self.no_gateway {
            config.gateway = false;
        }
        if let Some(model) = &self.agent_model {
            config.agent.model = Some(model.clone());
        }
    }
}

/// Run the server; returns the process exit code.
pub fn main(args: &[String], cwd: &Path, home: &AgentHome) -> i32 {
    let serve = match parse(args) {
        Ok(serve) => serve,
        Err(e) => {
            eprintln!("Error: {e}");
            return 1;
        }
    };
    if serve.help {
        print!("{USAGE}");
        return 0;
    }
    let cwd = match &serve.cwd {
        Some(dir) => {
            let dir = std::path::PathBuf::from(cli_args::resolve_path(cwd, dir));
            if !dir.is_dir() {
                eprintln!("Error: --cwd {} is not a directory", dir.display());
                return 1;
            }
            dir
        }
        None => cwd.to_path_buf(),
    };
    let cwd = cwd.as_path();
    let parsed = cli_args::parse(&serve.rest);
    let mut failed = false;
    for (severity, message) in &parsed.diagnostics {
        match severity {
            Severity::Error => {
                eprintln!("Error: {message}");
                failed = true;
            }
            Severity::Warning => eprintln!("Warning: {message}"),
        }
    }
    if !parsed.messages.is_empty() || !parsed.file_args.is_empty() {
        eprintln!("Error: qt serve takes no prompt; send tasks to POST /run or /stream");
        failed = true;
    }
    if failed {
        return 1;
    }
    let _ = qt_core::migrations::run_startup_migrations(cwd, home);
    let options = cli_args::runtime_options(&parsed, RunMode::Print, cwd, Some(home.root()));
    let runtime = match Runtime::build(options) {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("Error: {e:#}");
            return 1;
        }
    };
    for diagnostic in runtime.diagnostics() {
        eprintln!("Warning: {diagnostic}");
    }
    runtime.connect_mcp();
    let settings = runtime.engine().settings();
    let (mut config, diagnostics) =
        ServerConfig::from_settings(settings.raw(), |name| std::env::var(name).ok());
    for diagnostic in diagnostics
        .iter()
        .chain(&runtime.local_models().config().diagnostics)
    {
        eprintln!("Warning: {diagnostic}");
    }
    serve.apply(&mut config);
    let code = match crate::run(&runtime, config) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: {e:#}");
            1
        }
    };
    runtime.shutdown(std::time::Duration::from_secs(30));
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_server_and_runtime_flags() {
        let parsed = parse(&args(&[
            "--host",
            "0.0.0.0",
            "--port=4100",
            "--model",
            "local/qwen4",
            "--server-api-key",
            "k",
            "--no-gateway",
            "--offline",
        ]))
        .unwrap();
        assert_eq!(parsed.host.as_deref(), Some("0.0.0.0"));
        assert_eq!(parsed.port, Some(4100));
        assert_eq!(parsed.api_key.as_deref(), Some("k"));
        assert!(parsed.no_gateway);
        assert_eq!(parsed.rest, args(&["--model", "local/qwen4", "--offline"]));
        let mut config = ServerConfig::default();
        parsed.apply(&mut config);
        assert!(!config.gateway);
        assert_eq!(config.port, 4100);
    }

    #[test]
    fn inbound_key_never_enters_runtime_options() {
        let serve = parse(&args(&[
            "--api-key=server",
            "--model",
            "openrouter/test",
            "--provider-api-key",
            "upstream",
        ]))
        .unwrap();
        assert_eq!(serve.api_key.as_deref(), Some("server"));
        assert_eq!(
            cli_args::parse(&serve.rest).api_key.as_deref(),
            Some("upstream")
        );
        assert!(!serve.rest.iter().any(|v| v.contains("server")));
        assert!(parse(&args(&["--server-api-key=", "--host", "0.0.0.0"])).is_err());
        assert!(parse(&args(&["--api-key", "   "])).is_err());
        assert!(parse(&args(&["--api-key", "one", "--server-api-key", "two"])).is_err());
    }

    #[test]
    fn rejects_bad_flags() {
        assert!(parse(&args(&["--port", "x"])).is_err());
        assert!(parse(&args(&["--host"])).is_err());
        assert!(parse(&args(&["--no-agent", "--no-gateway"])).is_err());
    }
}
