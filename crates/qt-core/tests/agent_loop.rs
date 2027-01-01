//! End-to-end agent loop against a local OpenAI-compatible mock server.

use std::sync::{Arc, Mutex};

use qt_core::activity::{ActivityStore, RunOutcome};
use qt_core::message::{ContentBlock, Message, StopReason, UserContent};
use qt_core::provider::ModelRef;
use qt_core::{AgentEvent, AgentHome, CustomMessage, Delivery, Engine};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// Serve one canned SSE body per request, recording each request body.
async fn mock_server(responses: Vec<String>, requests: Arc<Mutex<Vec<serde_json::Value>>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for body in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let len = text[..split]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= split + 4 + len {
                        let json = &buf[split + 4..split + 4 + len];
                        requests
                            .lock()
                            .unwrap()
                            .push(serde_json::from_slice(json).unwrap());
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    port
}

fn sse(chunks: &[serde_json::Value]) -> String {
    let mut out: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    out.push_str("data: [DONE]\n\n");
    out
}

fn drain(engine: &Engine, rx: async_channel::Receiver<AgentEvent>) -> Vec<AgentEvent> {
    engine.block_on(async move {
        let mut events = Vec::new();
        while let Ok(event) = rx.recv().await {
            events.push(event);
        }
        events
    })
}

fn assert_admission_rejected(events: &[AgentEvent]) {
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::Warning(message) if message.contains("Too many active prompts")
    )));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::ActivityFinished(RunOutcome::Failed)))
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::AgentStart))
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::ActivityStarted(_)))
    );
}

#[test]
fn runs_tool_calls_and_persists_session() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("work");
    std::fs::create_dir_all(&workspace).unwrap();
    let home = AgentHome::new(dir.path().join("home"));

    let requests = Arc::new(Mutex::new(Vec::new()));
    let first = sse(&[
        serde_json::json!({"choices":[{"delta":{"content":"Writing it."}}]}),
        serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"write","arguments":"{\"path\":\"out.txt\",\"content\":\"made by qt\"}"}}]}}]}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":100,"completion_tokens":20,"total_tokens":120}}),
    ]);
    let second = sse(&[
        serde_json::json!({"choices":[{"delta":{"content":"Done."}}]}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":150,"completion_tokens":5,"total_tokens":155}}),
    ]);

    // The engine owns its runtime; the mock server runs on a separate one.
    let server_rt = tokio::runtime::Runtime::new().unwrap();
    let port = server_rt.block_on(mock_server(vec![first, second], requests.clone()));
    std::fs::create_dir_all(home.root()).unwrap();
    std::fs::write(
        home.settings_path(),
        serde_json::json!({"ollama": {"instances": [{"id": "local", "baseUrl": format!("http://127.0.0.1:{port}"), "enabled": true}]}})
            .to_string(),
    )
    .unwrap();

    let engine = Engine::new(home.clone(), &workspace).unwrap();
    let conv = engine.new_conversation(Some(ModelRef::new("ollama:local", "mock-model")));
    let rx = conv.prompt("please write a file", vec![]).unwrap();
    let events: Vec<AgentEvent> = engine.block_on(async move {
        let mut events = Vec::new();
        while let Ok(e) = rx.recv().await {
            events.push(e);
        }
        events
    });

    assert_eq!(
        std::fs::read_to_string(workspace.join("out.txt")).unwrap(),
        "made by qt"
    );
    assert!(matches!(events.first(), Some(AgentEvent::AgentStart)));
    assert!(
        matches!(events.last(), Some(AgentEvent::AgentEnd { aborted: false, usage }) if usage.output_tokens == 25)
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolStart(t) if t.name == "write"))
    );

    let messages = conv.messages();
    assert_eq!(messages.len(), 4, "{messages:#?}");
    let Message::Assistant(a) = &messages[1] else {
        panic!()
    };
    assert_eq!(a.stop_reason, StopReason::ToolCall);
    let Message::ToolResult(r) = &messages[2] else {
        panic!()
    };
    assert!(!r.is_error);
    let Message::Assistant(done) = &messages[3] else {
        panic!()
    };
    assert_eq!(done.content, vec![ContentBlock::text("Done.")]);
    assert_eq!(conv.context_tokens(), 155);

    // The second request carried the tool result back to the model.
    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let sent = reqs[1]["messages"].as_array().unwrap();
    assert_eq!(sent.last().unwrap()["role"], "tool");
    assert_eq!(sent.last().unwrap()["tool_call_id"], "call_1");
    assert_eq!(reqs[0]["model"], "mock-model");
    assert!(
        reqs[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Available tools")
    );

    // The session file resumes to the same conversation.
    let resumed = engine.open_conversation(&conv.session_path()).unwrap();
    assert_eq!(resumed.messages(), messages);
    assert_eq!(engine.sessions().len(), 1);
    assert_eq!(engine.sessions()[0].title, "please write a file");
}

#[test]
fn desktop_admission_rejects_every_prompt_entrypoint_and_recovers_after_release() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("work");
    std::fs::create_dir_all(&workspace).unwrap();
    let home = AgentHome::new(dir.path().join("home"));
    std::fs::create_dir_all(home.root()).unwrap();

    let requests = Arc::new(Mutex::new(Vec::new()));
    let response = sse(&[
        serde_json::json!({"choices":[{"delta":{"content":"accepted"}}]}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}),
    ]);
    let server_rt = tokio::runtime::Runtime::new().unwrap();
    let port = server_rt.block_on(mock_server(vec![response], requests.clone()));
    std::fs::write(
        home.settings_path(),
        serde_json::json!({"ollama": {"instances": [{"id": "local", "baseUrl": format!("http://127.0.0.1:{port}"), "enabled": true}]}})
            .to_string(),
    )
    .unwrap();

    let engine = Engine::builder(home.clone(), &workspace)
        .desktop_activity(true)
        .build()
        .unwrap();
    let conv = engine.new_conversation(Some(ModelRef::new("ollama:local", "mock-model")));
    let store = ActivityStore::new(&home);
    let mut held: Vec<_> = (0..8)
        .map(|i| {
            store
                .admit_prompt(&workspace, &format!("held-{i}"))
                .unwrap()
        })
        .collect();

    let custom = conv
        .send_custom_message(
            CustomMessage::new("test", UserContent::Text("custom trigger".into()), false),
            Delivery::FollowUp,
            true,
        )
        .unwrap()
        .expect("triggered custom message starts a run");
    assert_admission_rejected(&drain(&engine, custom));

    let compact = conv.compact(None).unwrap();
    assert_admission_rejected(&drain(&engine, compact));

    conv.send_custom_message(
        CustomMessage::new("test", UserContent::Text("queued next turn".into()), false),
        Delivery::NextTurn,
        true,
    )
    .unwrap();
    let rejected = conv.prompt("ordinary prompt", vec![]).unwrap();
    assert_admission_rejected(&drain(&engine, rejected));
    assert!(requests.lock().unwrap().is_empty());

    held.pop().unwrap().finish(RunOutcome::Completed).unwrap();
    let cursor = store.snapshot(None).unwrap().cursor;
    let accepted = conv.prompt("ordinary prompt", vec![]).unwrap();
    let AgentEvent::ActivityStarted(id) = accepted.recv_blocking().unwrap() else {
        panic!("expected durable admission before the first provider event");
    };
    // Closing a view must not cancel the run or release its journal lease early.
    drop(accepted);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while conv.is_running() {
        assert!(std::time::Instant::now() < deadline, "run did not finish");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let updates = store.snapshot(Some(&cursor)).unwrap().updates.unwrap();
    assert!(
        updates
            .iter()
            .any(|event| event.kind == "run.started" && event.activity_id == id)
    );
    assert!(
        updates
            .iter()
            .any(|event| event.kind == "run.completed" && event.activity_id == id)
    );

    let sent = requests.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].to_string().contains("queued next turn"));
}

#[test]
fn ephemeral_desktop_prompt_does_not_create_an_activity_journal() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("work");
    std::fs::create_dir_all(&workspace).unwrap();
    let home = AgentHome::new(dir.path().join("home"));
    std::fs::create_dir_all(home.root()).unwrap();

    let requests = Arc::new(Mutex::new(Vec::new()));
    let response = sse(&[
        serde_json::json!({"choices":[{"delta":{"content":"ephemeral"}}]}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}),
    ]);
    let server_rt = tokio::runtime::Runtime::new().unwrap();
    let port = server_rt.block_on(mock_server(vec![response], requests));
    std::fs::write(
        home.settings_path(),
        serde_json::json!({"ollama": {"instances": [{"id": "local", "baseUrl": format!("http://127.0.0.1:{port}"), "enabled": true}]}})
            .to_string(),
    )
    .unwrap();

    let engine = Engine::builder(home.clone(), &workspace)
        .desktop_activity(true)
        .ephemeral_sessions(true)
        .build()
        .unwrap();
    let conv = engine.new_conversation(Some(ModelRef::new("ollama:local", "mock-model")));
    let events = drain(&engine, conv.prompt("ephemeral prompt", vec![]).unwrap());
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::AgentStart))
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::ActivityStarted(_)))
    );
    assert!(events.contains(&AgentEvent::ActivityFinished(RunOutcome::Completed)));
    assert!(!home.root().join("activity/runs.json").exists());
}
