//! `settings.server` plus `qt-cli serve` flag overrides.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

pub const DEFAULT_HOST: &str = "127.0.0.1";
/// ai-stack's API port (`api.qtbits.com` proxies to Plex on it).
pub const DEFAULT_PORT: u16 = 4000;
pub const DEFAULT_API_KEY_ENV: &str = "QT_SERVER_API_KEY";
/// The ai-stack gateway accepted bodies up to 128 MiB (image edits).
pub const DEFAULT_MAX_BODY_BYTES: usize = 128 * 1024 * 1024;

/// The four ai-stack routes, cheapest first.
pub const ROUTES: [&str; 4] = [
    "local_only",
    "cheap_cloud",
    "strong_cloud",
    "reasoning_cloud",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub api_key: Option<String>,
    /// Serve a non-loopback address without an API key.
    pub allow_unauthenticated: bool,
    /// Proxy for `/v1` requests no local worker claims (the old gateway
    /// during a staged migration).
    pub upstream_url: Option<String>,
    /// `Access-Control-Allow-Origin: *` (the ai-stack gateway's behaviour).
    pub cors: bool,
    pub max_body_bytes: usize,
    pub gateway: bool,
    pub agent: AgentConfig,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentConfig {
    pub enabled: bool,
    /// Model for tasks without a route or `model` (`provider/id` or a
    /// local model id); `None` uses the qt default model.
    pub model: Option<String>,
    /// Model that classifies tasks into [`ROUTES`]; `None` disables routing.
    pub classifier_model: Option<String>,
    /// Route name to model.
    pub routes: BTreeMap<String, String>,
    /// Redact secrets from the task before it goes to a non-local model.
    pub redact_cloud: bool,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            model: None,
            classifier_model: None,
            routes: BTreeMap::new(),
            redact_cloud: true,
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.into(),
            port: DEFAULT_PORT,
            api_key: None,
            allow_unauthenticated: false,
            upstream_url: None,
            cors: false,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            gateway: true,
            agent: AgentConfig::default(),
        }
    }
}

fn string(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

impl ServerConfig {
    /// Read `settings.server`; `env` looks up environment variables.
    pub fn from_settings(
        settings: &Map<String, Value>,
        env: impl Fn(&str) -> Option<String>,
    ) -> (Self, Vec<String>) {
        let mut config = Self::default();
        let mut diagnostics = Vec::new();
        let empty = Map::new();
        let server = match settings.get("server") {
            Some(Value::Object(map)) => map,
            Some(_) => {
                diagnostics.push("settings.server must be an object".into());
                &empty
            }
            None => &empty,
        };
        if let Some(host) = string(server, "host") {
            config.host = host;
        }
        if let Some(port) = server.get("port") {
            match port.as_u64().and_then(|p| u16::try_from(p).ok()) {
                Some(port) => config.port = port,
                None => diagnostics.push("server.port must be a port number".into()),
            }
        }
        let key_env = string(server, "apiKeyEnv").unwrap_or_else(|| DEFAULT_API_KEY_ENV.into());
        config.api_key = env(&key_env)
            .filter(|k| !k.trim().is_empty())
            .or_else(|| string(server, "apiKey"));
        config.allow_unauthenticated = server
            .get("allowUnauthenticated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        config.upstream_url =
            string(server, "upstreamUrl").map(|u| u.trim_end_matches('/').to_string());
        config.cors = server.get("cors").and_then(Value::as_bool).unwrap_or(false);
        if let Some(mb) = server.get("maxBodyMb").and_then(Value::as_u64) {
            config.max_body_bytes = (mb.max(1) as usize).saturating_mul(1024 * 1024);
        }
        config.gateway = server
            .get("gateway")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if let Some(agent) = server.get("agent") {
            match agent.as_object() {
                Some(agent) => {
                    config.agent.enabled = agent
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    config.agent.model = string(agent, "model");
                    config.agent.classifier_model = string(agent, "classifierModel");
                    config.agent.redact_cloud = agent
                        .get("redactCloud")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    if let Some(routes) = agent.get("routes").and_then(Value::as_object) {
                        for (route, model) in routes {
                            if !ROUTES.contains(&route.as_str()) {
                                diagnostics.push(format!(
                                    "server.agent.routes.{route}: unknown route (expected {})",
                                    ROUTES.join(", ")
                                ));
                                continue;
                            }
                            match model.as_str().map(str::trim).filter(|m| !m.is_empty()) {
                                Some(model) => {
                                    config.agent.routes.insert(route.clone(), model.into());
                                }
                                None => diagnostics.push(format!(
                                    "server.agent.routes.{route} must be a model string"
                                )),
                            }
                        }
                    }
                }
                None => diagnostics.push("server.agent must be an object".into()),
            }
        }
        (config, diagnostics)
    }

    pub fn is_loopback(&self) -> bool {
        let host = self.host.trim_start_matches('[').trim_end_matches(']');
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// Refuse to expose the agent (which runs tools on this machine) or the
    /// GPU without a key, unless explicitly allowed.
    pub fn check_exposure(&self) -> Result<(), String> {
        if self.api_key.as_ref().is_some_and(|k| k.trim().is_empty()) {
            return Err("server API key must not be blank".into());
        }
        if self.api_key.is_none() && !self.is_loopback() && !self.allow_unauthenticated {
            return Err(format!(
                "refusing to listen on {} without an API key: set {DEFAULT_API_KEY_ENV}, server.apiKey or --server-api-key, or pass --allow-unauthenticated",
                self.host
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: Value, env: &[(&str, &str)]) -> (ServerConfig, Vec<String>) {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ServerConfig::from_settings(value.as_object().unwrap(), |name| {
            env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
        })
    }

    #[test]
    fn defaults_are_local_and_keyless() {
        let (config, diagnostics) = parse(json!({}), &[]);
        assert!(diagnostics.is_empty());
        assert_eq!((config.host.as_str(), config.port), ("127.0.0.1", 4000));
        assert!(config.check_exposure().is_ok());
    }

    #[test]
    fn reads_server_settings() {
        let (config, diagnostics) = parse(
            json!({"server": {"host": "0.0.0.0", "port": 4100, "apiKey": "file-key",
                "upstreamUrl": "http://127.0.0.1:8080/", "cors": true,
                "agent": {"model": "local/qwen4", "classifierModel": "local/qwen4",
                    "routes": {"local_only": "local/qwen4", "strong_cloud": "openrouter/x/y", "bogus": "z"}}}}),
            &[("QT_SERVER_API_KEY", "env-key")],
        );
        assert_eq!(config.api_key.as_deref(), Some("env-key"));
        assert_eq!(
            config.upstream_url.as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(config.agent.routes.len(), 2);
        assert!(config.cors);
        assert!(diagnostics[0].contains("routes.bogus"), "{diagnostics:?}");
        assert!(config.check_exposure().is_ok());
    }

    #[test]
    fn public_bind_needs_a_key_or_explicit_opt_out() {
        let (mut config, _) = parse(json!({"server": {"host": "0.0.0.0"}}), &[]);
        assert!(config.check_exposure().is_err());
        config.allow_unauthenticated = true;
        assert!(config.check_exposure().is_ok());
        for host in ["::1", "[::1]", "localhost", "127.0.0.2"] {
            config.host = host.into();
            config.allow_unauthenticated = false;
            assert!(config.is_loopback(), "{host}");
        }
    }
}
