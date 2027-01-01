//! JSON-lines bridge between the Agent Memory Benchmark (AMB) harness and
//! qt's real memory runtime.
//!
//! Each benchmark user gets its own [`MemoryRuntime`] (own agent home and
//! scope), so users never see each other's memories. One request per line on
//! stdin, one JSON response per line on stdout:
//!
//! - `{"op":"ingest","user":"u","docs":[{"id":"d","content":"..."}],"capture":false}`
//!   stores every document as one memory (`created_by: import`, `active`), or
//!   with `"capture":true` feeds each document through qt's automatic capture
//!   pipeline (signal-line extraction, candidates) as a finished episode.
//! - `{"op":"recall","user":"u","query":"...","k":10}` runs
//!   [`RecallService::recall`], the path behind `memory_recall` and
//!   `qt memory recall`.
//! - `{"op":"context","user":"u","query":"..."}` runs the coordinator, the
//!   path that builds the `<qt_memory_context>` message injected into the
//!   prompt (at most four memories, excerpted, 900-token budget).
//!
//! Every returned memory is mapped back to its benchmark document through its
//! provenance URI `amb://doc/<id>`.
//!
//! The memory pre-handler (a local model that picks which candidates are
//! injected) runs when these are set:
//! - `QT_AMB_PREHANDLER_EXE`: the `qt-cli` binary started as the isolated child;
//! - `QT_AMB_PREHANDLER_MODEL`: its model, e.g. `llama/qwen2-5-3b-instruct-q4-k-m`;
//! - `QT_AMB_SETTINGS`: a settings file copied into every user's agent home, so
//!   the child can resolve the model (only the `llama` section is needed).
//!
//! With the pre-handler on, `QT_AMB_PRESEARCH=0` turns off its query
//! pre-search, `QT_AMB_GATHER=0` its gather + condense step, and
//! `QT_AMB_GATHER_LIMIT` sets the gathered set's size (default 16).
//!
//! Usage: `cargo run --release -p qt-memory --example amb_bridge -- <state-dir>`

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use qt_core::message::Message;
use qt_memory::isolated::{IsolatedAgentRunner, ProcessAgentRunner};
use qt_memory::prehandler::PrehandlerModel;
use qt_memory::{
    CompletedEpisodeMetadata, MemoryCoordinatorSettings, MemoryRuntime, MemoryRuntimeOptions,
    MemoryStatus, MemoryType, MemoryWrite, Provenance, RecallRequest, RecalledMemory, SourceType,
};
use serde_json::{Value, json};

#[cfg(feature = "benchmark-trace")]
fn supporting_evidence() -> bool {
    std::env::var("QT_AMB_SUPPORTING_EVIDENCE").as_deref() == Ok("1")
}

const URI_PREFIX: &str = "amb://doc/";

struct User {
    runtime: MemoryRuntime,
    sequence: u64,
}

fn sanitize(user: &str) -> String {
    let cleaned: String = user
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{cleaned}-{:x}", fnv(user))
}

fn fnv(value: &str) -> u64 {
    value.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

fn open_user(root: &Path, user: &str) -> Result<User, String> {
    let dir = root.join(sanitize(user));
    let cwd = dir.join("workspace");
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    let home = dir.join("home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    if let Ok(settings) = std::env::var("QT_AMB_SETTINGS") {
        std::fs::copy(&settings, home.join("settings.json"))
            .map_err(|e| format!("copying {settings}: {e}"))?;
    }
    let runner = std::env::var("QT_AMB_PREHANDLER_EXE")
        .ok()
        .map(|exe| Arc::new(ProcessAgentRunner::new(exe)) as Arc<dyn IsolatedAgentRunner>);
    let options = MemoryRuntimeOptions {
        agent_home: home,
        cwd,
        session: "amb".into(),
        agent: "amb".into(),
        coordinator: MemoryCoordinatorSettings {
            enabled: true,
            automatic_recall: true,
            model: std::env::var("QT_AMB_PREHANDLER_MODEL").unwrap_or_default(),
            model_task: "recall_prehandler".into(),
            #[cfg(feature = "benchmark-trace")]
            benchmark_supporting_evidence: supporting_evidence(),
            pre_search: flag("QT_AMB_PRESEARCH"),
            gather: flag("QT_AMB_GATHER"),
            gather_limit: std::env::var("QT_AMB_GATHER_LIMIT")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(16),
            ..Default::default()
        },
        automatic_capture: true,
        background_processing: true,
        runner,
        ..Default::default()
    };
    let runtime = MemoryRuntime::new(options).map_err(|e| e.to_string())?;
    Ok(User {
        runtime,
        sequence: 0,
    })
}

/// An on-by-default switch: `0`, `false` or `off` turns it off.
fn flag(name: &str) -> bool {
    !matches!(std::env::var(name).as_deref(), Ok("0" | "false" | "off"))
}

fn doc_id(memory_uri: &str) -> Option<&str> {
    memory_uri.strip_prefix(URI_PREFIX)
}

fn recalled_json(item: &RecalledMemory) -> Value {
    json!({
        "doc_id": doc_id(&item.memory.provenance.source_uri),
        "memory_id": item.memory.id,
        "content": item.memory.content,
        "type": item.memory.memory_type.as_str(),
        "status": item.memory.status.as_str(),
        "score": item.score.total,
        "eligible_for_context": item.eligible_for_context,
    })
}

fn ingest(user: &mut User, request: &Value) -> Result<Value, String> {
    let capture = request["capture"].as_bool().unwrap_or(false);
    let docs = request["docs"].as_array().cloned().unwrap_or_default();
    let started = Instant::now();
    let scope = user.runtime.scope();
    let mut stored = 0usize;
    for doc in &docs {
        let id = doc["id"].as_str().unwrap_or_default();
        let content = doc["content"].as_str().unwrap_or_default();
        if content.trim().is_empty() {
            continue;
        }
        let uri = format!("{URI_PREFIX}{id}");
        if capture {
            user.runtime.enqueue_completed_episode(
                &[Message::user_text(content)],
                &uri,
                CompletedEpisodeMetadata {
                    ok: true,
                    ..Default::default()
                },
            );
        } else {
            user.runtime
                .memories()
                .remember(
                    &scope,
                    MemoryWrite {
                        memory_type: MemoryType::Observation,
                        status: MemoryStatus::Active,
                        provenance: Provenance {
                            source_type: SourceType::Document,
                            source_uri: uri,
                            created_by: "import".into(),
                            ..Default::default()
                        },
                        source: "amb".into(),
                        content: content.to_string(),
                        confidence: 0.8,
                        ..Default::default()
                    },
                )
                .map_err(|e| e.to_string())?;
        }
        stored += 1;
    }
    if capture && !user.runtime.wait_for_capture_idle(Duration::from_secs(600)) {
        return Err("capture worker did not finish within 600 s".into());
    }
    Ok(json!({
        "documents": stored,
        "memories": user.runtime.memory_count().map_err(|e| e.to_string())?,
        "elapsed_ms": started.elapsed().as_millis() as u64,
    }))
}

fn recall(user: &mut User, request: &Value) -> Result<Value, String> {
    let k = request["k"].as_u64().unwrap_or(10) as usize;
    let recall = RecallRequest {
        query: request["query"].as_str().unwrap_or_default().to_string(),
        result_limit: k,
        candidate_limit: k.max(50),
        min_lexical_ratio: request["min_ratio"]
            .as_f64()
            .unwrap_or(qt_memory::recall::DEFAULT_MIN_LEXICAL_RATIO),
        ..Default::default()
    };
    let results = user
        .runtime
        .recall()
        .recall(&user.runtime.scope(), &recall)
        .map_err(|e| e.to_string())?;
    Ok(json!({ "results": results.iter().take(k).map(recalled_json).collect::<Vec<_>>() }))
}

fn context(user: &mut User, request: &Value) -> Result<Value, String> {
    user.sequence += 1;
    let query = request["query"].as_str().unwrap_or_default();
    let augmentation = user
        .runtime
        .coordinator()
        .augment(
            0,
            user.sequence,
            &PrehandlerModel {
                provider: "amb".into(),
                api: String::new(),
                name: "amb".into(),
            },
            &[Message::user_text(query)],
            None,
        )
        .map_err(|e| e.to_string())?;
    let contribution = &augmentation.contribution;
    let mut docs = Vec::new();
    for id in &contribution.memory_ids {
        if let Ok(memory) = user.runtime.memories().get(&user.runtime.scope(), id) {
            docs.push(json!({
                "doc_id": doc_id(&memory.provenance.source_uri),
                "memory_id": memory.id,
                "content": memory.content,
                "status": memory.status.as_str(),
            }));
        }
    }
    let response = json!({
        "results": docs,
        "markdown": contribution.context_markdown,
        "estimated_tokens": contribution.estimated_tokens,
        "omission_reason": contribution.omission_reason,
        "warnings": contribution.warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
        "injected": augmentation.message.is_some(),
        "isolated_agent": augmentation.used_isolated_agent,
        "deterministic_fallback": augmentation.used_deterministic_fallback,
        "search_queries": augmentation.search_queries,
        "gathered": augmentation.gathered_candidate_count,
        "diagnostics": augmentation.diagnostics,
    });
    #[cfg(feature = "benchmark-trace")]
    let response = {
        let mut response = response;
        let scope = user.runtime.scope();
        let mut ids = Vec::new();
        for id in &augmentation.benchmark_candidate_ids {
            let memory = user
                .runtime
                .memories()
                .get(&scope, id)
                .map_err(|e| e.to_string())?;
            let doc = doc_id(&memory.provenance.source_uri)
                .ok_or_else(|| "benchmark candidate has no scoped document id".to_string())?;
            ids.push(doc.to_string());
        }
        response["shortlist_doc_ids"] = json!(ids);
        response["supporting_evidence"] = json!(supporting_evidence());
        response
    };
    Ok(response)
}

fn main() {
    let root = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: amb_bridge <state-dir>"),
    );
    // The pre-handler child runs in the user's workspace directory and finds
    // its settings through QT_CODING_AGENT_DIR, so the agent homes must be
    // absolute paths.
    std::fs::create_dir_all(&root).expect("creating the state directory");
    let root = std::fs::canonicalize(&root).expect("resolving the state directory");
    let mut users: HashMap<String, User> = HashMap::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = (|| -> Result<Value, String> {
            let request: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let op = request["op"].as_str().unwrap_or_default();
            if op == "ping" {
                return Ok(json!({"ok": true}));
            }
            let name = request["user"].as_str().unwrap_or("default").to_string();
            if !users.contains_key(&name) {
                let user = open_user(&root, &name)?;
                users.insert(name.clone(), user);
            }
            let user = users.get_mut(&name).expect("user opened");
            match op {
                "ingest" => ingest(user, &request),
                "recall" => recall(user, &request),
                "context" => context(user, &request),
                other => Err(format!("unknown op: {other}")),
            }
        })();
        let out = match response {
            Ok(value) => json!({"ok": true, "data": value}),
            Err(error) => json!({"ok": false, "error": error}),
        };
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
    for (_, user) in users {
        user.runtime.shutdown();
    }
}
