//! End to end: a qt runtime with one attached local worker (a mock
//! OpenAI-compatible server), served over HTTP.

use std::path::Path;
use std::sync::{Arc, Mutex};

use qt_runtime::{RunMode, Runtime, RuntimeOptions};
use qt_server::{Server, ServerConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

type Seen = Arc<Mutex<Vec<(String, Value)>>>;

async fn read_request(socket: &mut tokio::net::TcpStream) -> Option<(String, String, Value)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..split]).to_string();
        let mut first = head.lines().next()?.split_whitespace();
        let method = first.next()?.to_string();
        let path = first.next()?.to_string();
        let len: usize = head
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < split + 4 + len {
            let n = socket.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = serde_json::from_slice(&buf[split + 4..]).unwrap_or(Value::Null);
        return Some((method, path, body));
    }
}

/// A worker answering `/v1/models` and chat completions (streamed or not).
async fn mock_worker(seen: Seen) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            tokio::spawn(async move {
                let Some((_method, path, body)) = read_request(&mut socket).await else {
                    return;
                };
                seen.lock().unwrap().push((path.clone(), body.clone()));
                let (kind, payload) = if path == "/v1/models" {
                    (
                        "application/json",
                        json!({"object": "list", "data": []}).to_string(),
                    )
                } else if body["stream"] == true {
                    let chunk = |v: Value| format!("data: {v}\n\n");
                    (
                        "text/event-stream",
                        [
                            chunk(json!({"choices": [{"index": 0, "delta": {"content": "Hello from local"}}]})),
                            chunk(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
                                         "usage": {"prompt_tokens": 7, "completion_tokens": 3}})),
                            "data: [DONE]\n\n".into(),
                        ]
                        .concat(),
                    )
                } else {
                    (
                        "application/json",
                        json!({"choices": [{"message": {"role": "assistant", "content": "plain"}}],
                               "model": body["model"]})
                        .to_string(),
                    )
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(payload.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn build_runtime(home: &Path, work: &Path, worker: &str) -> Runtime {
    std::fs::create_dir_all(home).unwrap();
    std::fs::write(
        home.join("settings.json"),
        json!({
            "localModels": {"workers": [
                {"id": "strata", "kind": "attach", "baseUrl": worker,
                 "models": [{"id": "qwen4-strata", "upstream": "pack-id", "default": true}]}
            ]}
        })
        .to_string(),
    )
    .unwrap();
    Runtime::build(RuntimeOptions {
        agent_home: Some(home.to_path_buf()),
        mode: RunMode::Print,
        child_executable: Some("/nonexistent/qt-cli".into()),
        no_memory: true,
        no_extensions: true,
        tools: Some(vec!["read".into()]),
        ..RuntimeOptions::new(work)
    })
    .unwrap()
}

#[test]
fn serves_gateway_and_agent_api() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let seen: Seen = Arc::default();
    let bootstrap = tokio::runtime::Runtime::new().unwrap();
    let worker = bootstrap.block_on(mock_worker(seen.clone()));
    let runtime = build_runtime(&home, &work, &worker);

    let config = ServerConfig {
        api_key: Some("secret".into()),
        agent: qt_server::config::AgentConfig {
            model: Some("qwen4-strata".into()),
            ..Default::default()
        },
        ..ServerConfig::default()
    };
    let server = Arc::new(Server::new(&runtime, config));
    let engine = runtime.engine().clone();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let base = engine.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(qt_server::serve(server, listener, async {
            let _ = stop_rx.await;
        }));
        base
    });

    engine.block_on(async {
        let client = reqwest::Client::new();
        let get = |path: &str| client.get(format!("{base}{path}"));
        let post = |path: &str| client.post(format!("{base}{path}")).bearer_auth("secret");

        // Health is open; the rest needs the key.
        let health: Value = get("/health").send().await.unwrap().json().await.unwrap();
        assert_eq!(health["status"], "ok");
        assert_eq!(health["workers"][0]["id"], "strata");
        assert_eq!(get("/v1/models").send().await.unwrap().status(), 401);
        let wrong = get("/v1/models")
            .header("x-api-key", "nope")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 401);

        let models: Value = get("/v1/models")
            .header("x-api-key", "secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(models["data"][0]["id"], "qwen4-strata");
        assert_eq!(
            models["data"][0]["architecture"]["output_modalities"],
            json!(["text"])
        );

        // Gateway: default model, upstream rename, server key not forwarded.
        let completion: Value = post("/v1/chat/completions")
            .json(&json!({"messages": [{"role": "user", "content": "hi"}]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(completion["model"], "pack-id");
        let unknown = post("/v1/chat/completions")
            .json(&json!({"model": "nope", "messages": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(unknown.status(), 400);

        // Agent: a blocking run.
        let run: Value = post("/run")
            .json(&json!({"task": "Say hello"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(run["status"], "success", "{run}");
        assert_eq!(run["final_response"], "Hello from local");
        assert_eq!(run["route"], "local_only");
        assert_eq!(run["model"], "local/qwen4-strata");

        // A session, streamed.
        let created: Value = post("/sessions")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let session = created["session_id"].as_str().unwrap().to_string();
        let text = post("/stream")
            .json(&json!({"task": "Again", "session_id": session}))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let events: Vec<Value> = text
            .split("\n\n")
            .filter_map(|frame| frame.strip_prefix("data: "))
            .map(|data| serde_json::from_str(data).unwrap())
            .collect();
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(types.first(), Some(&"status"), "{text}");
        assert!(types.contains(&"token"), "{text}");
        assert!(types.contains(&"usage"), "{text}");
        let done = events.last().unwrap();
        assert_eq!(done["type"], "done", "{text}");
        assert_eq!(done["session_id"], session.as_str());

        let described: Value = client
            .get(format!("{base}/sessions/{session}"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(described["entry_count"], 1, "{described}");
        assert_eq!(described["entries"][0]["task"], "Again");
        let listed: Value = client
            .get(format!("{base}/sessions"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            listed["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == session.as_str()),
            "{listed}"
        );
        let missing = client
            .get(format!("{base}/sessions/..%2Fetc"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 404);

        let usage: Value = client
            .get(format!("{base}/usage"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(usage["total_calls"], 2, "{usage}");
        assert_eq!(usage["by_model"]["local/qwen4-strata"]["input_tokens"], 14);
        let reset = client
            .delete(format!("{base}/usage"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap();
        assert_eq!(reset.status(), 200);
    });

    let recorded = seen.lock().unwrap().clone();
    let chats: Vec<&Value> = recorded
        .iter()
        .filter(|(p, _)| p == "/v1/chat/completions")
        .map(|(_, b)| b)
        .collect();
    assert!(chats.iter().all(|b| b["model"] == "pack-id"), "{chats:?}");
    let _ = stop_tx.send(());
    runtime.shutdown(std::time::Duration::from_secs(1));
}
