//! ChatGPT subscription discovery. The Codex endpoint returns slugs and
//! capability descriptors, unlike the public OpenAI API's data[].id.
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ProviderConfig, ThinkingLevel, models, responses};
use crate::catalog::{ModelSpec, apply_discovered_overrides};
use crate::config::{AgentHome, Settings, write_json_atomic};

// The server gates the catalog by Codex protocol version, not qt's package version.
const CLIENT_VERSION: &str = "0.180.0";
pub(super) const CACHE: &str = "openai_codex_models.json";

fn endpoint(provider: &ProviderConfig) -> String {
    let url = responses::resolve_codex_url(&provider.base_url);
    format!("{}/models", url.trim_end_matches("/responses"))
}

// Only persist model metadata. The response also contains large instruction
// templates and feature settings that qt must neither store nor execute.
#[derive(Serialize, Deserialize)]
struct Snapshot {
    #[serde(default)]
    timestamp: i64,
    #[serde(default)]
    scope: String,
    account: String,
    endpoint: String,
    models: Vec<Descriptor>,
}

#[derive(Serialize, Deserialize)]
struct Descriptor {
    slug: String,
    display_name: Option<String>,
    context_window: Option<u64>,
    max_output_tokens: Option<u64>,
    input_modalities: Option<Vec<String>>,
    default_reasoning_level: Option<String>,
    supported_reasoning_levels: Option<Vec<Effort>>,
}

#[derive(Serialize, Deserialize)]
struct Effort {
    effort: String,
}

impl Descriptor {
    fn spec(self, base_url: &str) -> ModelSpec {
        let mut spec = ModelSpec::fallback(
            "openai-codex",
            "openai-codex-responses",
            base_url,
            &self.slug,
        );
        if let Some(name) = self.display_name.filter(|n| !n.trim().is_empty()) {
            spec.name = name;
        }
        if let Some(window) = self.context_window.filter(|n| *n > 0) {
            spec.context_window = window;
        }
        if let Some(max) = self.max_output_tokens.filter(|n| *n > 0) {
            spec.max_tokens = max;
        }
        if let Some(inputs) = self.input_modalities {
            spec.input = inputs;
        }
        if let Some(levels) = self.supported_reasoning_levels {
            spec.reasoning = !levels.is_empty();
            for level in ThinkingLevel::ALL {
                let effort = if level == ThinkingLevel::Off {
                    "none"
                } else {
                    level.as_str()
                };
                let supported = levels.iter().any(|l| l.effort == effort);
                spec.thinking_level_map
                    .insert(level.as_str().into(), supported.then(|| effort.to_owned()));
            }
            if spec.reasoning && spec.thinking_levels().is_empty() {
                spec.thinking_level_map
                    .insert("default".into(), Some("default".into()));
            }
        }
        if let Some(default) = self.default_reasoning_level {
            spec.metadata
                .insert("default_reasoning_level".into(), json!(default));
        }
        spec.metadata.insert("codexDiscovery".into(), json!(true));
        spec
    }
}

pub(super) struct Cached {
    account: String,
    endpoint: String,
    models: Arc<Vec<ModelSpec>>,
}

impl Cached {
    pub(super) fn load(home: &AgentHome) -> Option<Self> {
        let bytes = std::fs::read(home.root().join(CACHE)).ok()?;
        let snapshot = serde_json::from_slice::<Snapshot>(&bytes).ok()?;
        let base = snapshot.endpoint.strip_suffix("/models")?;
        let mut models: Vec<_> = snapshot.models.into_iter().map(|m| m.spec(base)).collect();
        apply_discovered_overrides(home, &mut models);
        Some(Self {
            account: snapshot.account,
            endpoint: snapshot.endpoint,
            models: Arc::new(models),
        })
    }

    pub(super) fn apply(&self, provider: &mut ProviderConfig) {
        let Some(token) = provider.api_key.as_deref() else {
            return;
        };
        let Ok(account) = responses::codex_account_id(provider, token) else {
            return;
        };
        if self.account == account && self.endpoint == endpoint(provider) {
            if provider.models.is_empty() {
                provider.models = self.models.clone();
            } else {
                models::merge(
                    Arc::make_mut(&mut provider.models),
                    self.models.iter().cloned(),
                );
            }
        }
    }
}

pub(crate) async fn discover(
    http: &reqwest::Client,
    provider: &ProviderConfig,
    settings: &Settings,
) -> Result<Vec<ModelSpec>> {
    let token = match &provider.oauth {
        Some(binding) => crate::auth::fresh_access_token(http, &provider.id, binding).await?,
        None => provider
            .api_key
            .clone()
            .context("Missing Codex access token")?,
    };
    let account = responses::codex_account_id(provider, &token)?;
    let endpoint = endpoint(provider);
    let body = models::get_json(
        http.get(&endpoint)
            .query(&[("client_version", CLIENT_VERSION)])
            .bearer_auth(token)
            .header("chatgpt-account-id", &account)
            .header("originator", "pi")
            .header("user-agent", responses::pi_user_agent()),
    )
    .await?;
    let entries = body
        .get("models")
        .and_then(Value::as_array)
        .context("Missing Codex models array")?;
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    let mut valid = entries.is_empty();
    for entry in entries {
        let Ok(mut model) = Descriptor::deserialize(entry) else {
            continue;
        };
        model.slug = model.slug.trim().into();
        if model.slug.is_empty() {
            continue;
        }
        valid = true;
        if entry.get("visibility").is_none_or(|v| v == "list")
            && seen.insert(model.slug.to_ascii_lowercase())
        {
            models.push(model);
        }
    }
    ensure!(valid, "Codex returned an invalid model list");
    let snapshot = Snapshot {
        timestamp: chrono::Utc::now().timestamp(),
        scope: super::refresh::fingerprint(&provider.base_url, &account),
        account,
        endpoint,
        models,
    };
    if let Some(home) = settings.home() {
        // Startup and periodic discovery can overlap. The atomic writer uses
        // one temporary filename per process, so serialize cache replacement.
        static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let path = home.root().join(CACHE);
        let value = json!(snapshot);
        let _ = tokio::task::spawn_blocking(move || {
            let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(error) = write_json_atomic(&path, &value, true) {
                tracing::warn!("Could not cache Codex models: {error}");
            }
        })
        .await;
    }
    let mut specs: Vec<_> = snapshot
        .models
        .into_iter()
        .map(|m| m.spec(&provider.base_url))
        .collect();
    if let Some(home) = settings.home() {
        apply_discovered_overrides(home, &mut specs);
    }
    Ok(specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{AuthStore, OAuthCredentials};
    use crate::provider::{
        configured_providers, list_models,
        test_server::{MockResponse, serve},
    };
    use base64::Engine as _;

    #[tokio::test]
    async fn discovers_refreshes_and_scopes_codex_models() {
        let jwt = format!(
            "h.{}.s",
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct"}}"#)
        );
        let (base, requests) = serve(vec![
            MockResponse::json(200, json!({"access_token":jwt,"refresh_token":"rotated","expires_in":3600}).to_string()),
            MockResponse::json(200, r#"{"models":[
                {"slug":"gpt-6.3-astra","visibility":"list","display_name":"Astra",
                 "context_window":272000,"input_modalities":["text","image"],
                 "default_reasoning_level":"medium","supported_reasoning_levels":[
                 {"effort":"medium"},{"effort":"xhigh"},{"effort":"max"},{"effort":"ultra"}],
                 "model_messages":"do not persist"},
                {"slug":"GPT-6.3-ASTRA"},{"slug":"hidden","visibility":"hide"},{"slug":" "},{}
            ]}"#),
            MockResponse::json(503, "unavailable"),
            MockResponse::json(200, r#"{"models":[{"slug":"new","input_modalities":["text"],"supported_reasoning_levels":[]}]}"#),
            MockResponse::json(200, r#"{"unexpected":[]}"#),
            MockResponse::json(200, r#"{"models":[{"slug":"new","visibility":"hide"}]}"#),
        ]).await;
        let dir = tempfile::tempdir().unwrap();
        let home = AgentHome::new(dir.path());
        std::fs::write(home.models_path(), r#"{"providers":{"openai-codex":{"modelOverrides":{"gpt-6.3-astra":{"maxTokens":32000}}}}}"#).unwrap();
        let settings = Settings::from_raw(
            serde_json::from_value(
                json!({"providers":{"openai-codex":{"baseUrl":format!("{base}/codex/responses")}}}),
            )
            .unwrap(),
            Some(home.clone()),
        );
        let mut auth = AuthStore::default();
        let credentials = |account: &str| OAuthCredentials {
            access: "original".into(),
            refresh: "refresh".into(),
            account_id: Some(account.into()),
            expires: i64::MAX,
            ..Default::default()
        };
        auth.set_oauth("openai-codex", &credentials("acct"));
        let provider = |auth: &AuthStore| {
            configured_providers(&settings, auth)
                .into_iter()
                .find(|p| p.id == "openai-codex")
                .unwrap()
        };
        let mut first = provider(&auth);
        let binding = first.oauth.as_mut().unwrap();
        binding.credentials.expires = 0;
        binding.token_url = Some(format!("{base}/token"));
        let http = reqwest::Client::new();
        let listed = list_models(&http, &first, &settings).await.unwrap();
        assert_eq!(listed.len(), 1);
        let model = &listed[0];
        assert_eq!(model.id, "gpt-6.3-astra");
        assert_eq!(model.name, "Astra");
        assert_eq!(model.context_window, Some(272000));
        assert_eq!(model.max_tokens, Some(32000));
        assert!(model.vision);
        assert_eq!(
            model.thinking_levels,
            [
                ThinkingLevel::Medium,
                ThinkingLevel::XHigh,
                ThinkingLevel::Max
            ]
        );
        assert_eq!(model.advertised_thinking, Some(ThinkingLevel::Medium));
        {
            let requests = requests.lock().unwrap();
            assert_eq!(requests[0].path, "/token");
            let get = &requests[1];
            assert_eq!(get.method, "GET");
            assert!(get.path.starts_with("/codex/models?client_version="));
            assert_eq!(get.headers["authorization"], format!("Bearer {jwt}"));
            assert_eq!(get.headers["chatgpt-account-id"], "acct");
        }
        let cache = std::fs::read_to_string(home.root().join(CACHE)).unwrap();
        assert!(!cache.contains("do not persist") && !cache.contains(&jwt));
        let cached = provider(&auth);
        assert_eq!(
            cached.model_spec(&model.id).thinking_levels(),
            model.thinking_levels
        );
        assert_eq!(
            list_models(&http, &cached, &settings).await.unwrap(),
            listed
        );
        let updated = list_models(&http, &cached, &settings).await.unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].id, "new");
        assert!(!updated[0].vision && !updated[0].reasoning);
        assert_eq!(provider(&auth).models[0].id, "new");
        auth.set_oauth("openai-codex", &credentials("other"));
        let other = provider(&auth);
        assert!(other.models.is_empty());
        assert!(list_models(&http, &other, &settings).await.is_err());
        auth.set_oauth("openai-codex", &credentials("acct"));
        let mut changed = first;
        changed.base_url = format!("{base}/other");
        Cached::load(&home).unwrap().apply(&mut changed);
        assert!(changed.models.is_empty());
        assert!(
            list_models(&http, &provider(&auth), &settings)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(provider(&auth).models.is_empty());
    }
}
