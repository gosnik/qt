//! Credentials: `auth.json`, provider environment variables, OAuth tokens.
//!
//! `auth.json` is written in the archived qt shape
//! `{ "version": 1, "providers": { "<id>": { "apiKey" | "token", "metadata" } } }`
//! where OAuth logins store the access token in `token` and the full
//! credential (`type: "oauth"`, `access`, `refresh`, `expires`, `accountId`)
//! in `metadata`. The legacy Pi shape (`{ "<id>": { "type": "api_key", "key" } }`
//! or `{ "<id>": { "type": "oauth", "access", ... } }` at the top level) is
//! migrated on load. Unknown keys are preserved.

#[cfg(test)]
mod cancel_test;
pub mod oauth;

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::config::{AgentHome, write_json_atomic};
use crate::message::now_millis;

/// OAuth tokens for a subscription provider.
#[derive(Clone, PartialEq, Default)]
pub struct OAuthCredentials {
    pub access: String,
    pub refresh: String,
    /// Expiry in Unix milliseconds (Anthropic already subtracts a 5 min margin).
    pub expires: i64,
    /// ChatGPT account id (openai-codex).
    pub account_id: Option<String>,
    /// Other fields kept from storage.
    pub extra: Map<String, Value>,
}

impl fmt::Debug for OAuthCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthCredentials")
            .field("expires", &self.expires)
            .field("account_id", &self.account_id)
            .finish_non_exhaustive()
    }
}

impl OAuthCredentials {
    pub fn is_expired(&self, now_ms: i64) -> bool {
        now_ms >= self.expires
    }

    /// The stored `metadata` object.
    pub fn to_metadata(&self) -> Value {
        let mut map = self.extra.clone();
        map.insert("type".into(), json!("oauth"));
        map.insert("access".into(), json!(self.access));
        map.insert("refresh".into(), json!(self.refresh));
        map.insert("expires".into(), json!(self.expires));
        if let Some(account) = &self.account_id {
            map.insert("accountId".into(), json!(account));
        }
        Value::Object(map)
    }

    fn from_metadata(metadata: &Value, token: Option<&str>) -> Option<Self> {
        let object = metadata.as_object()?;
        if object.get("type").and_then(Value::as_str) != Some("oauth") {
            return None;
        }
        let access = object
            .get("access")
            .and_then(Value::as_str)
            .or(token)?
            .trim()
            .to_string();
        if access.is_empty() {
            return None;
        }
        let mut extra = object.clone();
        for key in ["type", "access", "refresh", "expires", "accountId"] {
            extra.remove(key);
        }
        Some(Self {
            access,
            refresh: object
                .get("refresh")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            expires: object.get("expires").and_then(Value::as_i64).unwrap_or(0),
            account_id: object
                .get("accountId")
                .and_then(Value::as_str)
                .map(str::to_string),
            extra,
        })
    }
}

/// A stored credential.
#[derive(Clone, PartialEq)]
pub enum Credential {
    ApiKey(String),
    OAuth(OAuthCredentials),
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ApiKey(_) => f.write_str("ApiKey(<redacted>)"),
            Self::OAuth(c) => f.debug_tuple("OAuth").field(c).finish(),
        }
    }
}

impl Credential {
    /// The secret sent to the provider.
    pub fn secret(&self) -> &str {
        match self {
            Self::ApiKey(k) => k,
            Self::OAuth(c) => &c.access,
        }
    }
}

/// `auth.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuthStore {
    raw: Map<String, Value>,
    path: Option<PathBuf>,
    /// Provider entries changed since load; only these are written back so
    /// tokens refreshed by another session or process are not overwritten.
    dirty: std::collections::BTreeSet<String>,
    /// `--api-key` overrides held in memory only; they take precedence over
    /// stored credentials and are never written (archived qt `runtime_api_key`).
    runtime: std::collections::BTreeMap<String, String>,
}

fn trimmed(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

// A stable sidecar survives the atomic rename of auth.json. All writers use
// this lock for the read/merge/write transaction, including other processes.
fn lock_store(path: &Path) -> Result<File> {
    let parent = path.parent().context("auth path has no parent")?;
    fs::create_dir_all(parent)?;
    let name = path.file_name().context("auth path has no filename")?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(parent.join(lock_name))?;
    file.lock().context("locking credential store")?;
    Ok(file)
}

/// Convert a legacy Pi record into the qt v1 record.
fn migrate_record(record: &Value) -> Option<Value> {
    match record.get("type").and_then(Value::as_str)? {
        "api_key" => Some(json!({ "apiKey": trimmed(record.get("key"))? })),
        "oauth" => {
            let access = trimmed(record.get("access"))?;
            Some(json!({ "token": access, "metadata": record }))
        }
        _ => None,
    }
}

impl AuthStore {
    pub fn load(home: &AgentHome) -> Result<Self> {
        Self::load_path(&home.auth_path())
    }

    /// Load from an explicit path (legacy shapes are migrated in memory).
    pub fn load_path(path: &Path) -> Result<Self> {
        let mut raw: Map<String, Value> = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("parsing {}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        if raw.get("providers").is_some_and(|v| !v.is_object()) {
            anyhow::bail!("Invalid providers object in {}", path.display());
        }
        if !raw.contains_key("providers") {
            let legacy: Vec<String> = raw
                .iter()
                .filter(|(_, v)| v.get("type").is_some())
                .map(|(k, _)| k.clone())
                .collect();
            if !legacy.is_empty() {
                let mut providers = Map::new();
                for id in legacy {
                    if let Some(record) = raw.get(&id).and_then(migrate_record) {
                        raw.remove(&id);
                        providers.insert(id, record);
                    }
                }
                raw.insert("version".into(), json!(1));
                raw.insert("providers".into(), Value::Object(providers));
            }
        }
        Ok(Self {
            raw,
            path: Some(path.to_path_buf()),
            dirty: Default::default(),
            runtime: Default::default(),
        })
    }

    pub fn save(&self, home: &AgentHome) -> Result<()> {
        self.save_to(&home.auth_path())
    }

    /// Write the store. The current file is re-read and only provider
    /// entries changed through this store are replaced. Invalid files are
    /// left untouched.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let _lock = lock_store(path)?;
        self.save_unlocked(path)
    }

    fn save_unlocked(&self, path: &Path) -> Result<()> {
        let mut raw = {
            let mut raw = if !path.exists() && self.path.as_deref() != Some(path) {
                self.raw.clone()
            } else {
                Self::load_path(path)?.raw
            };
            let providers = raw.entry("providers").or_insert_with(|| json!({}));
            if !providers.is_object() {
                anyhow::bail!("Invalid providers object in {}", path.display());
            }
            let providers = providers.as_object_mut().expect("object");
            let ours = self.raw.get("providers").and_then(Value::as_object);
            for id in &self.dirty {
                match ours.and_then(|p| p.get(id)) {
                    Some(entry) => {
                        providers.insert(id.clone(), entry.clone());
                    }
                    None => {
                        providers.remove(id);
                    }
                }
            }
            raw
        };
        raw.entry("version").or_insert(json!(1));
        write_json_atomic(path, &Value::Object(raw), true)
    }

    /// Where this store was loaded from.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn entry(&self, provider: &str) -> Option<&Value> {
        let providers = self.raw.get("providers")?.as_object()?;
        providers.get(provider).or_else(|| {
            let wanted = provider.trim().to_lowercase();
            providers
                .iter()
                .find(|(k, _)| k.trim().to_lowercase() == wanted)
                .map(|(_, v)| v)
        })
    }

    fn entry_mut(&mut self, provider: &str) -> &mut Map<String, Value> {
        self.dirty.insert(provider.to_string());
        let providers = self.raw.entry("providers").or_insert_with(|| json!({}));
        if !providers.is_object() {
            *providers = json!({});
        }
        let providers = providers.as_object_mut().expect("object");
        let entry = providers
            .entry(provider.to_string())
            .or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        entry.as_object_mut().expect("object")
    }

    /// Provider ids with stored credentials.
    pub fn providers(&self) -> Vec<String> {
        self.raw
            .get("providers")
            .and_then(Value::as_object)
            .map(|p| {
                p.iter()
                    .filter(|(id, _)| self.credential(id).is_some())
                    .map(|(id, _)| id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The stored credential for `provider` (API key, token or OAuth).
    pub fn credential(&self, provider: &str) -> Option<Credential> {
        if let Some(key) = self.runtime_api_key(provider) {
            return Some(Credential::ApiKey(key.to_string()));
        }
        self.stored_credential(provider)
    }

    /// The `--api-key` override for `provider`, if one is set.
    pub fn runtime_api_key(&self, provider: &str) -> Option<&str> {
        self.runtime
            .get(&provider.trim().to_lowercase())
            .map(String::as_str)
    }

    /// The credential stored in `auth.json`, ignoring `--api-key`.
    pub fn stored_credential(&self, provider: &str) -> Option<Credential> {
        let entry = self.entry(provider)?;
        let token = trimmed(entry.get("token"));
        if let Some(metadata) = entry.get("metadata")
            && let Some(creds) = OAuthCredentials::from_metadata(metadata, token.as_deref())
        {
            return Some(Credential::OAuth(creds));
        }
        // Tolerate legacy records nested under `providers`.
        if let Some(creds) = OAuthCredentials::from_metadata(entry, None) {
            return Some(Credential::OAuth(creds));
        }
        trimmed(entry.get("apiKey"))
            .or_else(|| {
                (entry.get("type").and_then(Value::as_str) == Some("api_key"))
                    .then(|| trimmed(entry.get("key")))
                    .flatten()
            })
            .or(token)
            .map(Credential::ApiKey)
    }

    /// Stored secret for `provider`, falling back to its environment variables.
    pub fn api_key(&self, provider: &str) -> Option<String> {
        self.credential(provider)
            .map(|c| c.secret().to_string())
            .or_else(|| env_api_key(provider))
    }

    /// Stored secret (API key, token or OAuth access token); `--api-key` is not stored.
    pub fn stored_api_key(&self, provider: &str) -> Option<String> {
        self.stored_credential(provider)
            .map(|c| c.secret().to_string())
    }

    pub fn set_api_key(&mut self, provider: &str, key: &str) {
        let entry = self.entry_mut(provider);
        // A confirmed replacement must not leave an earlier subscription
        // credential active or available for a later refresh.
        if entry
            .get("metadata")
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            == Some("oauth")
        {
            entry.remove("metadata");
        }
        if entry.get("type").and_then(Value::as_str) == Some("oauth") {
            for key in ["type", "access", "refresh", "expires", "accountId"] {
                entry.remove(key);
            }
        }
        entry.remove("token");
        entry.insert("apiKey".into(), json!(key.trim()));
    }

    /// Refresh the persisted layer only. CLI overrides never leave their engine.
    pub(crate) fn replace_stored(&mut self, source: &Self) {
        self.raw.clone_from(&source.raw);
        self.path.clone_from(&source.path);
        self.dirty.clear();
    }

    /// Use `key` for `provider` in this process only (`--api-key`). It wins
    /// over any stored API key or OAuth login and is never saved.
    pub fn set_transient_api_key(&mut self, provider: &str, key: &str) {
        let id = provider.trim().to_lowercase();
        if key.trim().is_empty() {
            self.runtime.remove(&id);
        } else {
            self.runtime.insert(id, key.trim().to_string());
        }
    }

    /// Remove the stored API key (an OAuth login is kept).
    pub fn remove_api_key(&mut self, provider: &str) {
        self.dirty.insert(provider.to_string());
        let Some(providers) = self.raw.get_mut("providers").and_then(Value::as_object_mut) else {
            return;
        };
        if let Some(entry) = providers.get_mut(provider).and_then(Value::as_object_mut) {
            entry.remove("apiKey");
            if entry.is_empty() {
                providers.remove(provider);
            }
        }
    }

    /// Store OAuth credentials (replacing any API key for the provider).
    pub fn set_oauth(&mut self, provider: &str, credentials: &OAuthCredentials) {
        let entry = self.entry_mut(provider);
        entry.remove("apiKey");
        entry.insert("token".into(), json!(credentials.access));
        entry.insert("metadata".into(), credentials.to_metadata());
    }

    /// Remove every stored credential for `provider`; returns whether one existed.
    pub fn logout(&mut self, provider: &str) -> bool {
        self.dirty.insert(provider.to_string());
        self.raw
            .get_mut("providers")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.remove(provider))
            .is_some()
    }
}

/// Environment variables consulted for `provider`, in priority order.
pub fn env_var_names(provider: &str) -> &'static [&'static str] {
    match provider.trim().to_lowercase().as_str() {
        "github-copilot" => &["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"],
        "anthropic" => &["ANTHROPIC_OAUTH_TOKEN", "ANTHROPIC_API_KEY"],
        "openai" => &["OPENAI_API_KEY"],
        "azure-openai-responses" => &["AZURE_OPENAI_API_KEY"],
        "deepseek" => &["DEEPSEEK_API_KEY"],
        "google" => &["GEMINI_API_KEY"],
        "google-vertex" => &["GOOGLE_CLOUD_API_KEY"],
        "groq" => &["GROQ_API_KEY"],
        "cerebras" => &["CEREBRAS_API_KEY"],
        "xai" => &["XAI_API_KEY"],
        "openrouter" => &["OPENROUTER_API_KEY"],
        "vercel-ai-gateway" => &["AI_GATEWAY_API_KEY"],
        "zai" => &["ZAI_API_KEY"],
        "mistral" => &["MISTRAL_API_KEY"],
        "minimax" => &["MINIMAX_API_KEY"],
        "minimax-cn" => &["MINIMAX_CN_API_KEY"],
        "moonshotai" | "moonshotai-cn" => &["MOONSHOT_API_KEY"],
        "huggingface" => &["HF_TOKEN"],
        "fireworks" => &["FIREWORKS_API_KEY"],
        "together" => &["TOGETHER_API_KEY"],
        "opencode" | "opencode-go" => &["OPENCODE_API_KEY"],
        "kimi-coding" => &["KIMI_API_KEY"],
        "cloudflare-workers-ai" | "cloudflare-ai-gateway" => &["CLOUDFLARE_API_KEY"],
        "xiaomi" => &["XIAOMI_API_KEY"],
        "xiaomi-token-plan-cn" => &["XIAOMI_TOKEN_PLAN_CN_API_KEY"],
        "xiaomi-token-plan-ams" => &["XIAOMI_TOKEN_PLAN_AMS_API_KEY"],
        "xiaomi-token-plan-sgp" => &["XIAOMI_TOKEN_PLAN_SGP_API_KEY"],
        _ => &[],
    }
}

/// The first environment variable consulted for `provider`.
pub fn env_var_for(provider: &str) -> Option<&'static str> {
    env_var_names(provider).first().copied()
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Environment variables that are set for `provider`.
pub fn find_env_vars(provider: &str) -> Vec<&'static str> {
    env_var_names(provider)
        .iter()
        .copied()
        .filter(|name| env_nonempty(name).is_some())
        .collect()
}

/// Key from the environment; `"<authenticated>"` for ambient Vertex/Bedrock
/// credentials (archived qt `get_env_api_key`).
pub fn env_api_key(provider: &str) -> Option<String> {
    let key = provider.trim().to_lowercase();
    for name in env_var_names(&key) {
        if let Some(value) = env_nonempty(name) {
            let marker = value.trim() == "gcp-vertex-credentials"
                || (value.trim().len() > 2
                    && value.trim().starts_with('<')
                    && value.trim().ends_with('>'));
            if key == "google-vertex" && marker {
                continue;
            }
            return Some(value);
        }
    }
    match key.as_str() {
        "google-vertex" if has_vertex_adc() => Some("<authenticated>".into()),
        "amazon-bedrock" if has_bedrock_credentials() => Some("<authenticated>".into()),
        _ => None,
    }
}

fn has_vertex_adc() -> bool {
    let project = env_nonempty("GOOGLE_CLOUD_PROJECT").or_else(|| env_nonempty("GCLOUD_PROJECT"));
    if project.is_none() || env_nonempty("GOOGLE_CLOUD_LOCATION").is_none() {
        return false;
    }
    if let Some(path) = env_nonempty("GOOGLE_APPLICATION_CREDENTIALS") {
        return Path::new(&path).exists();
    }
    dirs::home_dir()
        .map(|h| {
            h.join(".config/gcloud/application_default_credentials.json")
                .exists()
        })
        .unwrap_or(false)
}

fn has_bedrock_credentials() -> bool {
    env_nonempty("AWS_PROFILE").is_some()
        || (env_nonempty("AWS_ACCESS_KEY_ID").is_some()
            && env_nonempty("AWS_SECRET_ACCESS_KEY").is_some())
        || [
            "AWS_BEARER_TOKEN_BEDROCK",
            "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
            "AWS_CONTAINER_CREDENTIALS_FULL_URI",
            "AWS_WEB_IDENTITY_TOKEN_FILE",
        ]
        .iter()
        .any(|n| env_nonempty(n).is_some())
}

fn join_names(names: &[&str]) -> String {
    let mut out = String::new();
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(if i + 1 == names.len() { " or " } else { ", " });
        }
        out.push_str(name);
    }
    out
}

/// Message shown when a provider has no credential (archived qt wording).
pub fn missing_credential_message(provider: &str) -> String {
    let key = provider.trim().to_lowercase();
    let display = if key.is_empty() {
        "the selected provider".to_string()
    } else {
        provider.trim().to_string()
    };
    let hint = match key.as_str() {
        "google-vertex" => "set GOOGLE_CLOUD_API_KEY or configure Google Application Default Credentials with GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION".to_string(),
        "amazon-bedrock" => "set AWS_PROFILE, AWS_ACCESS_KEY_ID/AWS_SECRET_ACCESS_KEY, or AWS_BEARER_TOKEN_BEDROCK".to_string(),
        _ => {
            let names = env_var_names(&key);
            if names.is_empty() {
                String::new()
            } else {
                format!("set {}", join_names(names))
            }
        }
    };
    let mut message = format!("No API key found for {display}.");
    if hint.is_empty() {
        message.push_str(" Run /login");
    } else {
        message.push_str(&format!(" {hint}, or run /login"));
    }
    if !key.is_empty() {
        message.push(' ');
        message.push_str(provider.trim());
    }
    message.push('.');
    message
}

/// The JWT claim holding the ChatGPT account.
pub const OPENAI_JWT_CLAIM: &str = "https://api.openai.com/auth";

/// Decode a JWT payload without verifying it.
pub fn decode_jwt_payload(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let trimmed = payload.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(trimmed))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// `chatgpt_account_id` from an OpenAI access token.
pub fn jwt_account_id(token: &str) -> Option<String> {
    decode_jwt_payload(token)?
        .get(OPENAI_JWT_CLAIM)?
        .get("chatgpt_account_id")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Run the OAuth login for `provider` and store the credentials in the
/// home's `auth.json` (replacing an API key for that provider).
pub async fn login_and_store(
    http: &reqwest::Client,
    home: &AgentHome,
    provider: &str,
    options: oauth::LoginOptions,
) -> Result<OAuthCredentials> {
    // Do not hold the file lock across a browser flow. Only the requested
    // provider must still match when we commit the completed exchange.
    let path = home.auth_path();
    let id = provider.to_owned();
    let (path, id, before) = tokio::task::spawn_blocking(move || {
        let before = AuthStore::load_path(&path)?.entry(&id).cloned();
        Ok::<_, anyhow::Error>((path, id, before))
    })
    .await??;
    let cancel = options.cancel.clone();
    let credentials = oauth::login(http, provider, options).await?;
    tokio::task::spawn_blocking(move || {
        let _lock = lock_store(&path)?;
        let mut store = AuthStore::load_path(&path)?;
        if cancel.is_cancelled() {
            anyhow::bail!("Login cancelled");
        }
        if store.entry(&id) != before.as_ref() {
            anyhow::bail!(
                "Credentials for {id} changed during sign-in. Sign in again to replace them."
            );
        }
        store.set_oauth(&id, &credentials);
        store.save_unlocked(&path)?;
        Ok(credentials)
    })
    .await?
}

/// Remove `provider`'s stored credentials from the home's `auth.json`.
pub fn logout(home: &AgentHome, provider: &str) -> Result<bool> {
    let mut store = AuthStore::load(home)?;
    let removed = store.logout(provider);
    if removed {
        store.save(home)?;
    }
    Ok(removed)
}

/// The provider's access token, refreshed (and persisted) when expired.
pub async fn fresh_access_token(
    http: &reqwest::Client,
    provider: &str,
    binding: &crate::provider::OAuthBinding,
) -> Result<String> {
    static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let read_current = || -> Result<OAuthCredentials> {
        if let Some(path) = &binding.auth_path {
            match AuthStore::load_path(path)?.stored_credential(provider) {
                Some(Credential::OAuth(stored)) => {
                    if let (Some(bound), Some(current)) =
                        (&binding.credentials.account_id, &stored.account_id)
                        && bound != current
                    {
                        return Err(anyhow!(
                            "OAuth account for {provider} changed; retry with the current login"
                        ));
                    }
                    Ok(stored)
                }
                _ => Err(anyhow!(
                    "OAuth credentials for {provider} were removed or replaced; run /login {provider}"
                )),
            }
        } else {
            Ok(binding.credentials.clone())
        }
    };
    let current = read_current()?;
    if !current.is_expired(now_millis()) {
        return Ok(current.access);
    }
    let _guard = REFRESH.lock().await;
    let current = read_current()?;
    if !current.is_expired(now_millis()) {
        return Ok(current.access);
    }
    if current.refresh.is_empty() {
        return Err(anyhow!(
            "OAuth credentials for {provider} have expired and have no refresh token; run /login {provider}"
        ));
    }
    let refreshed = match &binding.token_url {
        Some(url) => oauth::refresh_with(http, provider, &current.refresh, url).await,
        None => oauth::refresh_token(http, provider, &current.refresh).await,
    }
    .with_context(|| format!("refreshing the {provider} OAuth token"))?;
    let refreshed = OAuthCredentials {
        extra: current.extra.clone(),
        account_id: refreshed.account_id.clone().or(current.account_id.clone()),
        ..refreshed
    };
    if let Some(path) = &binding.auth_path {
        let _lock = lock_store(path)?;
        let mut store = AuthStore::load_path(path)?;
        if store.stored_credential(provider) != Some(Credential::OAuth(current)) {
            return Err(anyhow!(
                "OAuth credentials for {provider} changed during refresh; retry with the current login"
            ));
        }
        store.set_oauth(provider, &refreshed);
        store.save_unlocked(path)?;
    }
    Ok(refreshed.access)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_keys_and_preserves_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        std::fs::write(
            home.auth_path(),
            r#"{"version":1,"providers":{"zai":{"apiKey":" zk ","note":"x"}},"other":1}"#,
        )
        .unwrap();
        let mut store = AuthStore::load(&home).unwrap();
        assert_eq!(store.stored_api_key("ZAI").as_deref(), Some("zk"));
        store.set_api_key("openrouter", " sk-test ");
        store.save(&home).unwrap();
        let mut store = AuthStore::load(&home).unwrap();
        assert_eq!(
            store.stored_api_key("openrouter").as_deref(),
            Some("sk-test")
        );
        store.remove_api_key("openrouter");
        store.remove_api_key("zai");
        let raw = &store.raw;
        assert!(raw["providers"].get("openrouter").is_none());
        assert_eq!(raw["providers"]["zai"]["note"], "x");
        assert_eq!(raw["other"], 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(home.auth_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn saving_a_stale_store_keeps_entries_changed_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        let mut first = AuthStore::load(&home).unwrap();
        first.set_api_key("zai", "z1");
        first.save(&home).unwrap();
        let mut stale = AuthStore::load(&home).unwrap();
        // Another session refreshes an OAuth login meanwhile.
        let mut other = AuthStore::load(&home).unwrap();
        other.set_oauth(
            "anthropic",
            &OAuthCredentials {
                access: "new".into(),
                refresh: "r".into(),
                expires: 1,
                ..Default::default()
            },
        );
        other.save(&home).unwrap();
        stale.set_api_key("groq", "g");
        stale.save(&home).unwrap();
        let disk = AuthStore::load(&home).unwrap();
        assert_eq!(disk.stored_api_key("anthropic").as_deref(), Some("new"));
        assert_eq!(disk.stored_api_key("groq").as_deref(), Some("g"));
        assert_eq!(disk.stored_api_key("zai").as_deref(), Some("z1"));
        assert!(logout(&home, "groq").unwrap());
        assert!(!logout(&home, "groq").unwrap());
        assert!(AuthStore::load(&home).unwrap().credential("groq").is_none());
    }

    #[test]
    fn migrates_legacy_pi_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        std::fs::write(
            home.auth_path(),
            r#"{"anthropic":{"type":"api_key","key":"sk-ant"},
                "openai-codex":{"type":"oauth","access":"acc","refresh":"ref","expires":123,"accountId":"a1"},
                "broken":{"type":"weird"}}"#,
        )
        .unwrap();
        let store = AuthStore::load(&home).unwrap();
        assert_eq!(
            store.credential("anthropic"),
            Some(Credential::ApiKey("sk-ant".into()))
        );
        let Some(Credential::OAuth(c)) = store.credential("openai-codex") else {
            panic!()
        };
        assert_eq!(
            (c.access.as_str(), c.refresh.as_str(), c.expires),
            ("acc", "ref", 123)
        );
        assert_eq!(c.account_id.as_deref(), Some("a1"));
        let mut providers = store.providers();
        providers.sort();
        assert_eq!(providers, ["anthropic", "openai-codex"]);
        store.save(&home).unwrap();
        let text = std::fs::read_to_string(home.auth_path()).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["broken"], json!({"type":"weird"}));
        assert_eq!(saved["providers"]["anthropic"]["apiKey"], "sk-ant");
        assert_eq!(saved["providers"]["openai-codex"]["token"], "acc");
        assert_eq!(
            saved["providers"]["openai-codex"]["metadata"]["type"],
            "oauth"
        );
    }

    #[test]
    fn oauth_storage_and_logout() {
        let mut store = AuthStore::default();
        store.set_api_key("anthropic", "old");
        let creds = OAuthCredentials {
            access: "sk-ant-oat-1".into(),
            refresh: "r".into(),
            expires: 99,
            ..Default::default()
        };
        store.set_oauth("anthropic", &creds);
        assert_eq!(
            store.credential("anthropic"),
            Some(Credential::OAuth(creds))
        );
        assert_eq!(
            store.stored_api_key("anthropic").as_deref(),
            Some("sk-ant-oat-1")
        );
        assert!(store.logout("anthropic"));
        assert!(!store.logout("anthropic"));
        assert!(store.credential("anthropic").is_none());
        // A plain token record is used as a key (archived "auth.json token").
        let mut store = AuthStore::default();
        store.entry_mut("groq").insert("token".into(), json!("gt"));
        assert_eq!(
            store.credential("groq"),
            Some(Credential::ApiKey("gt".into()))
        );
    }

    #[test]
    fn runtime_api_key_overrides_oauth_and_is_never_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.json");
        let mut store = AuthStore::default();
        let creds = OAuthCredentials {
            access: "sk-ant-oat-1".into(),
            refresh: "r".into(),
            expires: 99,
            ..Default::default()
        };
        store.set_oauth("anthropic", &creds);
        store.save_to(&path).unwrap();

        let mut store = AuthStore::load_path(&path).unwrap();
        store.set_transient_api_key("Anthropic", " sk-cli ");
        assert_eq!(
            store.credential("anthropic"),
            Some(Credential::ApiKey("sk-cli".into()))
        );
        assert_eq!(store.api_key("anthropic").as_deref(), Some("sk-cli"));
        assert_eq!(store.runtime_api_key("anthropic"), Some("sk-cli"));
        // The stored login is untouched and still reported as stored.
        assert_eq!(
            store.stored_credential("anthropic"),
            Some(Credential::OAuth(creds.clone()))
        );
        assert_eq!(
            store.stored_api_key("anthropic").as_deref(),
            Some("sk-ant-oat-1")
        );
        // Saving after another change never writes the runtime key.
        store.set_api_key("openai", "sk-o");
        store.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("sk-cli"), "{text}");
        let reloaded = AuthStore::load_path(&path).unwrap();
        assert_eq!(
            reloaded.credential("anthropic"),
            Some(Credential::OAuth(creds))
        );
        // A runtime key for a provider with nothing stored.
        let mut store = AuthStore::default();
        store.set_transient_api_key("groq", "gk");
        assert_eq!(
            store.credential("groq"),
            Some(Credential::ApiKey("gk".into()))
        );
        assert!(store.stored_api_key("groq").is_none());
        store.set_transient_api_key("groq", "");
        assert!(store.credential("groq").is_none());
    }

    #[test]
    fn env_table_and_messages() {
        assert_eq!(
            env_var_names("anthropic"),
            ["ANTHROPIC_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
        );
        assert_eq!(env_var_for("moonshotai-cn"), Some("MOONSHOT_API_KEY"));
        assert_eq!(
            env_var_for("xiaomi-token-plan-sgp"),
            Some("XIAOMI_TOKEN_PLAN_SGP_API_KEY")
        );
        assert_eq!(env_var_for("nope"), None);
        assert_eq!(
            missing_credential_message("anthropic"),
            "No API key found for anthropic. set ANTHROPIC_OAUTH_TOKEN or ANTHROPIC_API_KEY, or run /login anthropic."
        );
        assert_eq!(
            missing_credential_message("github-copilot"),
            "No API key found for github-copilot. set COPILOT_GITHUB_TOKEN, GH_TOKEN or GITHUB_TOKEN, or run /login github-copilot."
        );
        assert_eq!(
            missing_credential_message("custom"),
            "No API key found for custom. Run /login custom."
        );
    }

    #[test]
    fn extracts_jwt_account() {
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let payload =
            engine.encode(r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acc_9"}}"#);
        assert_eq!(
            jwt_account_id(&format!("h.{payload}.s")).as_deref(),
            Some("acc_9")
        );
        assert_eq!(jwt_account_id("h.e30.s"), None);
        assert_eq!(jwt_account_id("not-a-jwt"), None);
    }

    #[tokio::test]
    async fn codex_login_is_stored_and_configures_the_provider() {
        use crate::provider::test_server::{MockResponse, serve};
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let jwt = format!(
            "h.{}.s",
            engine.encode(r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct-9"}}"#)
        );
        let (token_base, requests) = serve(vec![MockResponse::json(
            200,
            json!({"access_token": jwt, "refresh_token": "rt", "expires_in": 3600}).to_string(),
        )])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        // An existing API key for another provider survives the login.
        let mut store = AuthStore::default();
        store.set_api_key("openai", "sk-o");
        store.save(&home).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (url_tx, url_rx) = async_channel::bounded::<oauth::AuthInfo>(1);
        let mut options = oauth::LoginOptions::new(move |info| {
            let _ = url_tx.try_send(info);
        });
        options.callback_listener = Some(listener);
        options.endpoints = Some(oauth::Endpoints {
            authorize_url: "http://127.0.0.1:9/oauth/authorize".into(),
            token_url: format!("{token_base}/oauth/token"),
            callback_host: "127.0.0.1".into(),
            callback_port: port,
            callback_path: "/auth/callback".into(),
            redirect_uri: format!("http://localhost:{port}/auth/callback"),
        });
        let http = reqwest::Client::new();
        let task_home = home.clone();
        let task_http = http.clone();
        let mut task = tokio::spawn(async move {
            login_and_store(&task_http, &task_home, "openai-codex", options).await
        });
        let info = tokio::select! {
            info = url_rx.recv() => match info {
                Ok(info) => info,
                Err(_) => panic!("login dropped the authorization URL channel: {:?}", (&mut task).await),
            },
            result = &mut task => panic!("login ended before providing an authorization URL: {result:?}"),
        };
        let url = reqwest::Url::parse(&info.url).unwrap();
        let state = url
            .query_pairs()
            .find(|(k, _)| k == "state")
            .unwrap()
            .1
            .into_owned();
        // The browser redirect lands on the localhost callback server.
        let page = http
            .get(format!(
                "http://127.0.0.1:{port}/auth/callback?code=cb-code&state={state}"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(page.status().as_u16(), 200);
        task.await.unwrap().unwrap();
        assert!(requests.lock().unwrap()[0].body.contains("code=cb-code"));

        let store = AuthStore::load(&home).unwrap();
        assert_eq!(store.stored_api_key("openai").as_deref(), Some("sk-o"));
        let Some(Credential::OAuth(c)) = store.credential("openai-codex") else {
            panic!("login not stored")
        };
        assert_eq!(c.account_id.as_deref(), Some("acct-9"));
        assert_eq!(c.refresh, "rt");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(home.auth_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let settings = crate::config::Settings::load(&home).unwrap();
        let codex = crate::provider::configured_providers(&settings, &store)
            .into_iter()
            .find(|p| p.id == "openai-codex")
            .unwrap();
        assert!(codex.is_ready());
        assert_eq!(codex.oauth.unwrap().credentials.access, c.access);

        assert!(logout(&home, "openai-codex").unwrap());
        assert!(!logout(&home, "openai-codex").unwrap());
        let store = AuthStore::load(&home).unwrap();
        assert!(store.credential("openai-codex").is_none());
        assert_eq!(store.stored_api_key("openai").as_deref(), Some("sk-o"));
    }

    #[tokio::test]
    async fn fresh_tokens_are_reused_and_newer_stored_tokens_win() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.json");
        let http = reqwest::Client::new();
        let valid = OAuthCredentials {
            access: "a1".into(),
            refresh: "r1".into(),
            expires: now_millis() + 60_000,
            ..Default::default()
        };
        let binding = crate::provider::OAuthBinding {
            credentials: valid.clone(),
            auth_path: Some(path.clone()),
            token_url: None,
        };
        let mut initial = AuthStore::default();
        initial.set_oauth("anthropic", &valid);
        initial.save_to(&path).unwrap();
        assert_eq!(
            fresh_access_token(&http, "anthropic", &binding)
                .await
                .unwrap(),
            "a1"
        );

        // Expired in memory, but another process stored a fresh token.
        let mut store = AuthStore::default();
        store.set_oauth(
            "anthropic",
            &OAuthCredentials {
                access: "a2".into(),
                ..valid.clone()
            },
        );
        store.save_to(&path).unwrap();
        let stale = crate::provider::OAuthBinding {
            credentials: OAuthCredentials {
                expires: 0,
                ..valid
            },
            auth_path: Some(path),
            token_url: None,
        };
        assert_eq!(
            fresh_access_token(&http, "anthropic", &stale)
                .await
                .unwrap(),
            "a2"
        );

        let no_refresh = crate::provider::OAuthBinding {
            credentials: OAuthCredentials {
                access: "x".into(),
                expires: 0,
                ..Default::default()
            },
            auth_path: None,
            token_url: None,
        };
        let err = fresh_access_token(&http, "openai-codex", &no_refresh)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("run /login openai-codex"));
    }

    #[tokio::test]
    async fn revoked_or_corrupt_store_never_uses_cached_oauth() {
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        let credentials = OAuthCredentials {
            access: "cached".into(),
            refresh: "refresh".into(),
            expires: now_millis() + 60_000,
            ..Default::default()
        };
        let mut store = AuthStore::load(&home).unwrap();
        store.set_oauth("anthropic", &credentials);
        store.save(&home).unwrap();
        let binding = crate::provider::OAuthBinding {
            credentials,
            auth_path: Some(home.auth_path()),
            token_url: None,
        };
        logout(&home, "anthropic").unwrap();
        let http = reqwest::Client::new();
        assert!(
            fresh_access_token(&http, "anthropic", &binding)
                .await
                .is_err()
        );
        let mut stale = binding;
        stale.credentials.expires = 0;
        assert!(
            fresh_access_token(&http, "anthropic", &stale)
                .await
                .is_err()
        );
        assert!(
            AuthStore::load(&home)
                .unwrap()
                .stored_credential("anthropic")
                .is_none()
        );
        fs::write(home.auth_path(), "{broken").unwrap();
        assert!(
            fresh_access_token(&http, "anthropic", &stale)
                .await
                .is_err()
        );
        assert!(store.save(&home).is_err());
        assert_eq!(fs::read_to_string(home.auth_path()).unwrap(), "{broken");
    }

    #[tokio::test]
    async fn refresh_cannot_restore_logged_out_or_replaced_credentials() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        for replace in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let home = AgentHome::new(dir.path());
            let credentials = OAuthCredentials {
                access: "old".into(),
                refresh: "old-refresh".into(),
                expires: 0,
                ..Default::default()
            };
            let mut store = AuthStore::load(&home).unwrap();
            store.set_oauth("anthropic", &credentials);
            store.save(&home).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (arrived_tx, arrived_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                use std::io::{BufRead, BufReader};
                let mut request = BufReader::new(&stream);
                let mut size = None;
                for line in request.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = Some(n.trim().parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; size.unwrap()];
                request.read_exact(&mut body).unwrap();
                assert!(String::from_utf8_lossy(&body).contains("old-refresh"));
                arrived_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                let body =
                    r#"{"access_token":"new","refresh_token":"new-refresh","expires_in":3600}"#;
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            });
            let binding = crate::provider::OAuthBinding {
                credentials,
                auth_path: Some(home.auth_path()),
                token_url: Some(url),
            };
            let task = tokio::spawn(async move {
                fresh_access_token(&reqwest::Client::new(), "anthropic", &binding).await
            });
            arrived_rx.await.unwrap();
            if replace {
                let mut replacement = AuthStore::load(&home).unwrap();
                replacement.set_api_key("anthropic", "replacement");
                replacement.save(&home).unwrap();
            } else {
                logout(&home, "anthropic").unwrap();
            }
            release_tx.send(()).unwrap();
            assert!(task.await.unwrap().is_err());
            server.join().unwrap();
            let saved = AuthStore::load(&home)
                .unwrap()
                .stored_credential("anthropic");
            assert_eq!(
                saved,
                replace.then(|| Credential::ApiKey("replacement".into()))
            );
        }
    }
}
