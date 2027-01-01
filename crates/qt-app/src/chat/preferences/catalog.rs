//! One discovery job and last usable listing per open project. Each conversation
//! still owns its selection, model scope and expanded tree rows.
use async_channel::{Receiver, TryRecvError};
use qt_core::{Engine, ModelInfo, engine::ModelListing};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Listing {
    pub models: Vec<ModelInfo>,
    pub status: String,
}

#[derive(Clone, Default)]
pub(crate) struct ProjectCatalog(Arc<Mutex<Cache>>);

#[derive(Default)]
struct Cache {
    auth: Option<(u64, bool)>,
    settings_revision: Option<u64>,
    provider_settings: Vec<Option<serde_json::Value>>,
    listing: Arc<Listing>,
    fresh_until: Option<Instant>,
    pending: Option<Receiver<Update>>,
}

enum Update {
    Seed(Vec<ModelInfo>),
    Finished(Instant, ModelListing),
    Failed(Instant, String),
}

impl ProjectCatalog {
    pub(crate) fn invalidate(&self) {
        *self.0.lock().expect("project model catalog") = Cache::default();
    }

    // The slash command refreshed only the managed providers. Preserve the
    // visible tree until the next ordinary full listing has incorporated it.
    pub(crate) fn refresh_completed(&self) {
        let mut cache = self.0.lock().expect("project model catalog");
        cache.pending = None;
        cache.fresh_until = Some(Instant::now());
    }

    pub(super) fn view(&self, engine: &Engine, force: bool) -> (Arc<Listing>, bool) {
        let mut cache = self.0.lock().expect("project model catalog");
        let auth = (engine.auth_revision(), engine.is_offline());
        let revision = engine.settings_revision();
        if cache.auth != Some(auth) || cache.settings_revision != Some(revision) {
            let settings = engine.settings();
            let providers = ["providers", "ollama", "llama", "localModels"]
                .map(|key| settings.raw().get(key).cloned())
                .to_vec();
            if cache.auth != Some(auth) || cache.provider_settings != providers {
                *cache = Cache::default();
            }
            cache.auth = Some(auth);
            cache.settings_revision = Some(revision);
            cache.provider_settings = providers;
        }

        while let Some(rx) = &cache.pending {
            match rx.try_recv() {
                Ok(Update::Seed(models)) => {
                    cache.listing = Arc::new(Listing {
                        models,
                        status: String::new(),
                    });
                }
                Ok(Update::Finished(at, results)) => {
                    let mut models = Vec::new();
                    let mut errors = Vec::new();
                    for (provider, result) in results {
                        match result {
                            Ok(found) => models.extend(found),
                            Err(error) => {
                                models.extend(
                                    cache
                                        .listing
                                        .models
                                        .iter()
                                        .filter(|m| m.provider == provider)
                                        .cloned(),
                                );
                                errors.push(format!("{provider} · {error}"));
                            }
                        }
                    }
                    let retry = !errors.is_empty();
                    let status = if retry {
                        errors.join("\n")
                    } else {
                        format!("{} models available", models.len())
                    };
                    cache.listing = Arc::new(Listing { models, status });
                    cache.finish(at, retry);
                }
                Err(TryRecvError::Empty) => break,
                outcome => {
                    let (at, status) = match outcome {
                        Ok(Update::Failed(at, reason)) => (at, reason),
                        _ => (Instant::now(), "Model discovery stopped.".into()),
                    };
                    cache.listing = Arc::new(Listing {
                        models: cache.listing.models.clone(),
                        status,
                    });
                    cache.finish(at, true);
                }
            }
        }

        if cache.pending.is_none()
            && (force || cache.fresh_until.is_none_or(|t| t <= Instant::now()))
        {
            let cold = cache.fresh_until.is_none();
            let (tx, rx) = async_channel::unbounded();
            cache.pending = Some(rx);
            let engine = engine.clone();
            engine.clone().spawn(async move {
                if cold {
                    let seed = engine.cached_models();
                    if !seed.is_empty() && tx.try_send(Update::Seed(seed)).is_err() {
                        return;
                    }
                }
                let update = match engine.list_models_for_picker(force).await {
                    Ok(list) => Update::Finished(Instant::now(), list),
                    Err(error) => Update::Failed(Instant::now(), error.to_string()),
                };
                let _ = tx.try_send(update);
            });
        }
        (cache.listing.clone(), cache.pending.is_some())
    }
}

impl Cache {
    fn finish(&mut self, at: Instant, retry: bool) {
        self.pending = None;
        self.fresh_until = Some(at + Duration::from_secs(if retry { 60 } else { 300 }));
    }
}
