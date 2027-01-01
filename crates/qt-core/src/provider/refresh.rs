//! Per-provider refresh deadlines shared by the initial listing, background
//! service and manual refresh. Cached results never advance the success clock.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, Semaphore};

use super::{ProviderConfig, codex_models, models, responses};
use crate::catalog::ModelSpec;
use crate::config::{AgentHome, write_json_atomic};

pub(crate) const PROVIDERS: &[&str] = &["openai", "openai-codex", "openrouter"];
const DAY: i64 = 24 * 3600;
const RETRY: i64 = 3600;

pub(crate) fn managed(p: &ProviderConfig) -> bool {
    p.backend.is_none() && PROVIDERS.contains(&p.id.as_str())
}

pub(crate) fn scope(p: &ProviderConfig) -> String {
    let key = p.api_key.as_deref().unwrap_or_default();
    let account = (p.id == "openai-codex")
        .then(|| responses::codex_account_id(p, key).ok())
        .flatten();
    fingerprint(&p.base_url, account.as_deref().unwrap_or(key))
}

pub(crate) fn fingerprint(base: &str, identity: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(base.trim_end_matches('/'));
    hash.update([0]);
    hash.update(identity);
    format!("{:x}", hash.finalize())
}

#[derive(Deserialize)]
struct Stamp {
    timestamp: i64,
    scope: Option<String>,
}

fn read_stamp(path: &std::path::Path) -> Option<Stamp> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn retry_path(home: &AgentHome, p: &ProviderConfig) -> PathBuf {
    home.root().join(format!("{}_models_retry.json", p.id))
}

fn remaining(now: i64, stamp: i64, interval: i64) -> Duration {
    if stamp <= 0 || stamp > now {
        return Duration::ZERO;
    }
    Duration::from_secs(interval.saturating_sub(now - stamp).max(0) as u64)
}

fn delay(home: &AgentHome, p: &ProviderConfig) -> Duration {
    let now = chrono::Utc::now().timestamp();
    let scope = scope(p);
    if let Some(retry) = read_stamp(&retry_path(home, p))
        && retry.scope.as_ref() == Some(&scope)
    {
        return remaining(now, retry.timestamp, RETRY);
    }
    let path = match p.id.as_str() {
        "openai" => home.root().join(crate::catalog::openai::CACHE),
        "openai-codex" => home.root().join(codex_models::CACHE),
        "openrouter" => home.openrouter_cache_path(),
        _ => return Duration::ZERO,
    };
    read_stamp(&path)
        .filter(|s| {
            s.scope.as_ref() == Some(&scope)
                || (s.scope.is_none()
                    && p.id == "openrouter"
                    && p.base_url == crate::catalog::openrouter::BASE_URL)
        })
        .map(|s| remaining(now, s.timestamp, DAY))
        .unwrap_or_default()
}

// Several project runtimes can share the same agent home. Serialize only
// discovery for the same snapshot and recheck its deadline after admission.
fn gate(path: PathBuf) -> Arc<Semaphore> {
    static GATES: LazyLock<Mutex<HashMap<PathBuf, Weak<Semaphore>>>> =
        LazyLock::new(Mutex::default);
    let mut gates = GATES.lock().expect("catalog gates");
    gates.retain(|_, gate| gate.strong_count() > 0);
    if let Some(gate) = gates.get(&path).and_then(Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(Semaphore::new(1));
    gates.insert(path, Arc::downgrade(&gate));
    gate
}

// A read-only agent home must not cause immediate repeated requests.
struct Volatile {
    scope: String,
    until: Instant,
    models: Vec<ModelSpec>,
}

#[derive(Default)]
pub(crate) struct Schedule {
    volatile: Mutex<HashMap<String, Volatile>>,
    pending: Mutex<HashSet<String>>,
    pub changed: Notify,
}

impl Schedule {
    pub fn invalidate(&self, id: &str) {
        if PROVIDERS.contains(&id) {
            self.pending
                .lock()
                .expect("pending catalogs")
                .insert(id.to_owned());
            self.changed.notify_one();
        }
    }

    pub fn due_in(&self, home: &AgentHome, p: &ProviderConfig) -> Duration {
        if self
            .pending
            .lock()
            .expect("pending catalogs")
            .contains(&p.id)
        {
            return Duration::ZERO;
        }
        if let Some(entry) = self.volatile.lock().expect("volatile catalogs").get(&p.id)
            && entry.scope == scope(p)
        {
            return entry.until.saturating_duration_since(Instant::now());
        }
        delay(home, p)
    }

    pub async fn list(
        &self,
        engine: &crate::engine::Engine,
        id: &str,
        force: bool,
    ) -> Result<Vec<ModelSpec>> {
        let home = engine.home();
        let _permit = gate(home.root().join(id)).acquire_owned().await?;
        let provider = engine
            .provider(id)
            .filter(|p| p.is_ready() && managed(p))
            .ok_or_else(|| anyhow::anyhow!("{id} is no longer configured"))?;
        let login = self.pending.lock().expect("pending catalogs").remove(id);
        if !force && !login && !self.due_in(home, &provider).is_zero() {
            if let Some(entry) = self.volatile.lock().expect("volatile catalogs").get(id)
                && entry.scope == scope(&provider)
            {
                return Ok(entry.models.clone());
            }
            return Ok(provider.models.as_ref().clone());
        }
        let settings = engine.settings();
        let result = models::discover_specs(engine.http(), &provider, &settings).await;
        let path = retry_path(home, &provider);
        let persisted = if result.is_ok() {
            let _ = std::fs::remove_file(path);
            delay(home, &provider).as_secs() >= (DAY - 1) as u64
        } else {
            let failure =
                json!({"timestamp":chrono::Utc::now().timestamp(), "scope":scope(&provider)});
            write_json_atomic(&path, &failure, true).is_ok()
        };
        let mut memory = self.volatile.lock().expect("volatile catalogs");
        let previous = memory
            .remove(id)
            .filter(|entry| entry.scope == scope(&provider));
        let keep_previous = result.is_err() && previous.is_some();
        let interval = if result.is_ok() { DAY } else { RETRY };
        // Preserve the last usable volatile catalog even when the failed
        // request's retry stamp reached disk. Manual callers still see the error.
        let fallback = previous.map(|entry| entry.models);
        let result = match (result, fallback.as_ref()) {
            (Err(_), Some(models)) if !force => Ok(models.clone()),
            (result, _) => result,
        };
        if !persisted || keep_previous {
            memory.insert(
                id.to_owned(),
                Volatile {
                    scope: scope(&provider),
                    until: Instant::now() + Duration::from_secs(interval as u64),
                    models: result
                        .as_deref()
                        .unwrap_or_else(|_| fallback.as_deref().unwrap_or(&provider.models))
                        .to_vec(),
                },
            );
        }
        self.changed.notify_one();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::provider::test_server::{MockResponse, serve};
    use serde_json::Value;

    fn age(path: &std::path::Path, seconds: i64) {
        let mut snapshot: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        snapshot["timestamp"] = json!(chrono::Utc::now().timestamp() - seconds);
        write_json_atomic(path, &snapshot, true).unwrap();
    }

    #[test]
    fn daily_deadlines_manual_refresh_and_failure_retry_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        let server = tokio::runtime::Runtime::new().unwrap();
        for id in PROVIDERS.iter().copied() {
            let response = |model: &str| {
                let body = if id == "openai-codex" {
                    json!({"models":[{"slug":model,"visibility":"list"}]})
                } else {
                    json!({"data":[{"id":model}]})
                };
                MockResponse::json(200, body.to_string())
            };
            let (base, requests) = server.block_on(serve(vec![
                response("gpt-old"),
                MockResponse::json(503, "unavailable"),
                response("gpt-retry"),
                response("gpt-manual"),
                MockResponse::json(503, "manual refresh failed"),
                response("gpt-login"),
            ]));
            let auth = |account: &str| {
                let credential = if id == "openai-codex" {
                    json!({"type":"oauth","access":"access","refresh":"refresh","accountId":account,"expires":i64::MAX})
                } else {
                    json!({"type":"api_key","key":account})
                };
                write_json_atomic(&home.auth_path(), &json!({(id):credential}), true).unwrap();
            };
            auth("first");
            write_json_atomic(
                &home.settings_path(),
                &json!({"providers":{(id):{"baseUrl":base}}}),
                true,
            )
            .unwrap();
            let build = || Engine::new(home.clone(), dir.path()).unwrap();
            let engine = build();
            let get = |engine: &Engine| {
                let listing = engine.block_on(engine.list_models()).unwrap();
                listing
                    .into_iter()
                    .find(|(p, _)| p == id)
                    .unwrap()
                    .1
                    .unwrap()
                    .into_iter()
                    .filter(|m| m.id.starts_with("gpt-"))
                    .map(|m| m.id)
                    .collect::<Vec<_>>()
            };
            let refresh = engine.start_model_refresh();
            assert!(get(&engine).contains(&"gpt-old".to_string()), "{id}");
            engine.block_on(refresh.stop_and_wait());
            let path = match id {
                "openai" => home.root().join(crate::catalog::openai::CACHE),
                "openai-codex" => home.root().join(codex_models::CACHE),
                _ => home.openrouter_cache_path(),
            };
            let engine = build();
            assert!(
                engine
                    .cached_models()
                    .iter()
                    .any(|m| m.provider == id && m.id == "gpt-old"),
                "{id} missing cache at {path:?}, exists {}",
                path.exists()
            );
            assert!(get(&engine).contains(&"gpt-old".to_string()));
            assert_eq!(requests.lock().unwrap().len(), 1, "{id} startup");
            age(&path, DAY);
            assert!(get(&engine).contains(&"gpt-old".to_string()));
            let engine = build();
            assert!(get(&engine).contains(&"gpt-old".to_string()));
            assert_eq!(requests.lock().unwrap().len(), 2, "{id} retry too soon");
            age(&retry_path(&home, &engine.provider(id).unwrap()), RETRY);
            let retried = get(&engine);
            assert!(retried.contains(&"gpt-retry".to_string()));
            assert!(!retried.contains(&"gpt-old".to_string()));
            engine.block_on(engine.refresh_models().unwrap()).unwrap();
            assert!(get(&engine).contains(&"gpt-manual".to_string()));
            let failed = engine.block_on(engine.refresh_models().unwrap()).unwrap();
            assert!(
                failed.iter().any(|(p, result)| p == id && result.is_err()),
                "{id}: {failed:?}"
            );
            assert!(get(&engine).contains(&"gpt-manual".to_string()));
            auth("second");
            engine.reload_auth().unwrap();
            assert!(get(&engine).contains(&"gpt-login".to_string()));
            assert_eq!(requests.lock().unwrap().len(), 6, "{id}");
        }
    }
}
