//! End to end: a qt runtime with one attached local worker (a mock
//! OpenAI-compatible server), served over HTTP.

use std::path::Path;
use std::sync::{Arc, Mutex};

use qt_core::workflow::providers::supra::{
    self, PREPARE_RESULT_MIME, PREPARE_ROUTE, PREPARE_WORKER,
};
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
                } else if path == PREPARE_ROUTE {
                    (PREPARE_RESULT_MIME, "fixture preparation response".into())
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
                 "models": [{"id": "qwen4-strata", "upstream": "pack-id", "default": true}]},
                {"id": PREPARE_WORKER, "kind": "attach", "baseUrl": worker, "paths": [PREPARE_ROUTE],
                 "models": [{"id": PREPARE_WORKER, "input": ["image"], "output": ["3d", "aligned_materials"]}]},
                {"id": supra::WORKER, "kind": "attach", "baseUrl": worker, "paths": ["/v1/3d/generations"],
                 "models": [{"id": supra::WORKER, "input": ["image", "3d"], "output": ["3d"]}]},
                {"id": supra::BUNDLE_WORKER, "kind": "attach", "baseUrl": worker, "paths": [supra::ROUTE],
                 "models": [{"id": supra::BUNDLE_WORKER, "input": ["aligned_materials"], "output": ["3d"]}]}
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
        assert_eq!(models["data"][1]["media"]["endpoint"], PREPARE_ROUTE);
        assert_eq!(models["data"][1]["media"]["result"], PREPARE_RESULT_MIME);
        let models = models["data"].as_array().unwrap();
        let legacy_supra = models.iter().find(|model| model["id"] == supra::WORKER).unwrap();
        assert!(legacy_supra["media"].get("bundle").is_none());
        let typed_supra = models.iter().find(|model| model["id"] == supra::BUNDLE_WORKER).unwrap();
        assert_eq!(typed_supra["media"]["endpoint"], supra::ROUTE);
        assert_eq!(typed_supra["media"]["bundle"], supra::BUNDLE_MIME);

        let bundle = post("/v1/assets")
            .header("content-type", supra::BUNDLE_MIME)
            .body("bundle")
            .send()
            .await
            .unwrap();
        assert_eq!(bundle.status(), 201);
        let bundle: Value = bundle.json().await.unwrap();
        let typed = post(supra::ROUTE)
            .json(&json!({"model": supra::BUNDLE_WORKER, "bundle": {"asset_id": bundle["id"]}}))
            .send()
            .await
            .unwrap();
        assert_eq!(typed.status(), 200);
        let legacy = post("/v1/3d/generations")
            .json(&json!({"model": supra::WORKER, "geometry": "Z2VvbWV0cnk="}))
            .send()
            .await
            .unwrap();
        assert_eq!(legacy.status(), 200);
        {
            let wire = seen.lock().unwrap();
            assert!(wire.iter().any(|(path, body)| path == supra::ROUTE
                && body["model"] == supra::BUNDLE_WORKER
                && body["bundle"] == "data:application/vnd.qt.supra-observations+zip;base64,YnVuZGxl"));
            assert!(wire.iter().any(|(path, body)| path == "/v1/3d/generations"
                && body["model"] == supra::WORKER && body["geometry"] == "Z2VvbWV0cnk="));
        }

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

        let unauthorized = client
            .post(format!("{base}/v1/assets"))
            .header("content-type", "image/png")
            .body("pixel")
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), 401);
        let upload = post("/v1/assets")
            .header("content-type", "image/png")
            .body("pixel")
            .send()
            .await
            .unwrap();
        assert_eq!(upload.status(), 201);
        let asset: Value = upload.json().await.unwrap();
        let asset_id = asset["id"].as_str().unwrap();
        let job = post("/v1/jobs")
            .json(&json!({
                "path": "/v1/chat/completions",
                "request": {
                    "model": "qwen4-strata",
                    "messages": [{
                        "role": "user",
                        "content": [{"type": "image_url", "image_url": {"url": {"asset_id": asset_id}}}]
                    }]
                }
            }))
            .send().await.unwrap();
        assert_eq!(job.status(), 202);
        let job: Value = job.json().await.unwrap();
        let job_path = format!("/v1/jobs/{}", job["id"].as_str().unwrap());
        let done = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let status: Value = get(&job_path).bearer_auth("secret")
                    .send().await.unwrap().json().await.unwrap();
                match status["status"].as_str() {
                    Some("queued" | "running") => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                    _ => return status,
                }
            }
        }).await.unwrap();
        assert_eq!(done["status"], "succeeded", "{done}");
        let result = get(&format!("{job_path}/result")).bearer_auth("secret").send().await.unwrap();
        assert_eq!(result.status(), 200);
        assert!(result.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
        let request = seen.lock().unwrap().iter().find_map(|(_, request)| {
            request.pointer("/messages/0/content/0/image_url/url").cloned()
        });
        assert_eq!(request, Some(json!("data:image/png;base64,cGl4ZWw=")));

        let job = post("/v1/jobs")
            .json(&json!({
                "path": PREPARE_ROUTE,
                "request": { "model": PREPARE_WORKER, "image": { "asset_id": asset_id } }
            }))
            .send().await.unwrap();
        assert_eq!(job.status(), 202);
        let job: Value = job.json().await.unwrap();
        let job_path = format!("/v1/jobs/{}", job["id"].as_str().unwrap());
        let done = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let status: Value = get(&job_path).bearer_auth("secret")
                    .send().await.unwrap().json().await.unwrap();
                match status["status"].as_str() {
                    Some("queued" | "running") => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                    _ => return status,
                }
            }
        }).await.unwrap();
        assert_eq!(done["status"], "succeeded", "{done}");
        let result = get(&format!("{job_path}/result")).bearer_auth("secret").send().await.unwrap();
        assert_eq!(result.status(), 200);
        assert_eq!(result.headers()["content-type"], PREPARE_RESULT_MIME);
        assert_eq!(result.text().await.unwrap(), "fixture preparation response");
        let request = seen.lock().unwrap().iter().find_map(|(path, request)| {
            (path == PREPARE_ROUTE).then(|| request["image"].clone())
        });
        assert_eq!(request, Some(json!("data:image/png;base64,cGl4ZWw=")));

        let deleted = client.delete(format!("{base}/v1/assets/{asset_id}"))
            .bearer_auth("secret").send().await.unwrap();
        assert_eq!(deleted.status(), 204);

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

#[test]
fn cloud_run_redacts_task_and_read_results_unless_disabled() {
    for redact in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let work = dir.path().join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let secret = "sk-abcdefghijklmnopqrstuvwxyz0123456789";
        std::fs::write(
            work.join("notes.txt"),
            format!("visible-file API_KEY=secretmarker {secret}"),
        )
        .unwrap();
        let bootstrap = tokio::runtime::Runtime::new().unwrap();
        let seen: Seen = Arc::default();
        let captured = seen.clone();
        let base = bootstrap.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else { break };
                    let seen = captured.clone();
                    tokio::spawn(async move {
                        let Some((_, path, body)) = read_request(&mut socket).await else { return };
                        let n = { let mut requests = seen.lock().unwrap(); requests.push((path.clone(), body)); requests.iter().filter(|(p, _)| p.ends_with("/chat/completions")).count() };
                        let payload = if n == 1 {
                            format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n", json!({"choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":"call_read","type":"function","function":{"name":"read","arguments":"{\"path\":\"notes.txt\"}"}}]}}]}), json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}))
                        } else {
                            format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n", json!({"choices":[{"index":0,"delta":{"content":"finished"}}]}), json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))
                        };
                        let head = format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", payload.len());
                        let _ = socket.write_all(head.as_bytes()).await;
                        let _ = socket.write_all(payload.as_bytes()).await;
                    });
                }
            });
            address
        });
        std::fs::write(
            home.join("models.json"),
            json!({"providers":{"openrouter":{"apiKey":"fixture","baseUrl":base}}}).to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join("settings.json"),
            json!({"defaultProvider":"openrouter","defaultModel":"test/model"}).to_string(),
        )
        .unwrap();
        let runtime = Runtime::build(RuntimeOptions {
            agent_home: Some(home),
            mode: RunMode::Print,
            no_memory: true,
            no_extensions: true,
            tools: Some(vec!["read".into()]),
            ..RuntimeOptions::new(&work)
        })
        .unwrap();
        let config = ServerConfig {
            allow_unauthenticated: true,
            agent: qt_server::config::AgentConfig {
                model: Some("openrouter/test/model".into()),
                redact_cloud: redact,
                ..Default::default()
            },
            ..Default::default()
        };
        let engine = runtime.engine().clone();
        let server = Arc::new(Server::new(&runtime, config));
        engine.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let endpoint = format!("{base}/run");
            let (stop, rx) = tokio::sync::oneshot::channel::<()>();
            tokio::spawn(qt_server::serve(server, listener, async {
                let _ = rx.await;
            }));
            let client = reqwest::Client::new();
            let session: Value = client.post(format!("{base}/sessions")).send().await.unwrap().json().await.unwrap();
            let id = session["session_id"].as_str().unwrap();
            let result: Value = client
                .post(&endpoint)
                .json(&json!({"session_id": session["session_id"], "task": format!("visible-task API_KEY=secretmarker {secret}")}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(result["status"], "success", "{result}");
            let replay: Value = client.post(&endpoint).json(&json!({"session_id": id, "task": "replay"})).send().await.unwrap().json().await.unwrap();
            assert_eq!(replay["status"], "success", "{replay}");
            let requests = seen.lock().unwrap();
            let posts: Vec<_> = requests
                .iter()
                .filter(|(p, _)| p.ends_with("/chat/completions"))
                .map(|(_, b)| b.to_string())
                .collect();
            assert_eq!(posts.len(), 3, "{posts:?}");
            assert!(posts[0].contains("visible-task"));
            assert!(posts[1].contains("visible-file"));
            assert!(posts[2].contains("visible-file"));
            for post in &posts {
                assert_eq!(post.contains("secretmarker"), !redact, "{post}");
                assert_eq!(post.contains(secret), !redact, "{post}");
            }
            assert!(
                std::fs::read_to_string(work.join("notes.txt"))
                    .unwrap()
                    .contains(secret)
            );
            let saved = runtime.engine().sessions();
            assert!(
                saved.iter().any(|row| std::fs::read_to_string(&row.path).is_ok_and(|text| text.lines().any(|line| {
                    serde_json::from_str::<Value>(line).is_ok_and(|entry| entry["message"]["role"] == "toolResult" && line.contains("secretmarker") && line.contains(secret))
                }))),
                "local session must preserve raw history"
            );
            let _ = stop.send(());
        });
        runtime.shutdown(std::time::Duration::from_secs(1));
    }
}
