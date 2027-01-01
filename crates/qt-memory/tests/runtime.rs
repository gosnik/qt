use std::sync::{Arc, Mutex};
use std::time::Duration;

use qt_core::harness::hooks::ModelContextEvent;
use qt_core::message::{AssistantMessage, ContentBlock, Message, ToolResultMessage};
use qt_core::provider::{ModelRef, Request};
use qt_memory::coordinator::CONTEXT_MESSAGE_PREAMBLE;
use qt_memory::integration::{augment_request, insert_before_current_user, logical_input};
use qt_memory::isolated::{IsolatedAgentRequest, IsolatedAgentResult, IsolatedAgentRunner};
use qt_memory::runtime::{CaptureHooks, episode_text};
use qt_memory::*;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// Records requests and answers with fixed final outputs: pre-search
/// requests (recognised by their system prompt) get `search_output`, the
/// relevance selection gets `output`.
struct FakeRunner {
    output: Mutex<String>,
    search_output: Mutex<String>,
    requests: Mutex<Vec<IsolatedAgentRequest>>,
    searches: Mutex<Vec<IsolatedAgentRequest>>,
}

impl FakeRunner {
    fn new(output: &str) -> Arc<Self> {
        Arc::new(Self {
            output: Mutex::new(output.into()),
            search_output: Mutex::new("{\"version\":1,\"queries\":[]}".into()),
            requests: Mutex::new(Vec::new()),
            searches: Mutex::new(Vec::new()),
        })
    }
}

impl IsolatedAgentRunner for FakeRunner {
    fn run(&self, request: &IsolatedAgentRequest) -> Result<IsolatedAgentResult> {
        let search = request
            .arguments
            .iter()
            .any(|argument| argument == qt_memory::presearch::SYSTEM_PROMPT);
        let (log, output) = if search {
            (&self.searches, &self.search_output)
        } else {
            (&self.requests, &self.output)
        };
        log.lock().unwrap().push(request.clone());
        Ok(IsolatedAgentResult {
            final_output: output.lock().unwrap().clone(),
            ..Default::default()
        })
    }
}

fn runtime(
    home: &std::path::Path,
    cwd: &std::path::Path,
    runner: Option<Arc<dyn IsolatedAgentRunner>>,
) -> MemoryRuntime {
    runtime_with(
        home,
        cwd,
        runner,
        MemoryCoordinatorSettings {
            enabled: true,
            model: "test/selector".into(),
            ..Default::default()
        },
    )
}

fn runtime_with(
    home: &std::path::Path,
    cwd: &std::path::Path,
    runner: Option<Arc<dyn IsolatedAgentRunner>>,
    coordinator: MemoryCoordinatorSettings,
) -> MemoryRuntime {
    MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.into(),
        cwd: cwd.into(),
        session: "s1".into(),
        agent: "s1".into(),
        coordinator,
        runner,
        ..Default::default()
    })
    .unwrap()
}

fn add_active(runtime: &MemoryRuntime, content: &str, memory_type: MemoryType) -> String {
    runtime
        .store()
        .add(
            &runtime.scope(),
            MemoryWrite {
                content: content.into(),
                memory_type,
                status: MemoryStatus::Active,
                provenance: Provenance {
                    source_type: SourceType::File,
                    source_uri: "file:notes.md".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap()
}

fn model_event(messages: Vec<Message>) -> ModelContextEvent {
    ModelContextEvent {
        model: ModelRef::new("ollama", "qwen"),
        request: Request {
            messages,
            ..Default::default()
        },
        turn_index: 0,
        cancel: Default::default(),
    }
}

#[test]
fn augmentor_inserts_context_before_current_user_message() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let selected = FakeRunner::new("");
    let runtime = runtime(home.path(), cwd.path(), Some(selected.clone()));
    let id = add_active(
        &runtime,
        "Run tests with cargo nextest",
        MemoryType::Procedural,
    );
    let answer = json!({
        "version": 1, "logical_input_sequence": 2, "context_markdown": "", "memory_ids": [id],
        "block_ids": [], "warnings": [], "estimated_tokens": 0, "omission_reason": "",
        "candidate_pack_hash": "", "output_hash": "",
    });
    *selected.output.lock().unwrap() = answer.to_string();
    let event = model_event(vec![
        Message::user_text("hello"),
        Message::user_text("how do I run tests with cargo?"),
    ]);
    assert_eq!(logical_input(&event.request.messages).0, 2);
    let request = augment_request(&runtime, &event, 1).expect("memory injected");
    assert_eq!(request.messages.len(), 3);
    let Message::User { content, .. } = &request.messages[1] else {
        panic!("memory message is user-role");
    };
    let text = content.plain_text();
    assert!(text.starts_with(CONTEXT_MESSAGE_PREAMBLE));
    assert!(text.contains("<qt_memory_context>"));
    assert!(text.contains(&format!(
        "[Procedure {id}; status=active; confidence=0.5]\nRun tests with cargo nextest\n"
    )));
    let child = selected.requests.lock().unwrap()[0].clone();
    assert_eq!(&child.arguments[..2], ["--mode", "json"]);
    assert!(child.arguments.contains(&"--no-memory".to_string()));
    assert!(
        child
            .environment
            .contains(&("QT_MEMORY_PREHANDLER".to_string(), "1".to_string()))
    );
    let payload: Value = serde_json::from_str(&child.stdin_payload).unwrap();
    assert_eq!(payload["logical_input_sequence"], 2);
    assert_eq!(payload["candidates"][0]["id"], json!(id));
    let receipts = runtime
        .store()
        .session_events(&runtime.scope(), "recall_receipt", 10, 0)
        .unwrap();
    let receipt: Value = serde_json::from_str(&receipts[0].payload_json).unwrap();
    assert_eq!(receipt["isolated_agent"], true);
    assert_eq!(receipt["deterministic_fallback"], false);
    assert_eq!(receipt["outcome"], "injected");
    assert_eq!(
        runtime
            .store()
            .get(&runtime.scope(), &id)
            .unwrap()
            .access_count,
        1
    );

    // The same logical input is served from the cache (no second child).
    augment_request(&runtime, &event, 1).unwrap();
    assert_eq!(selected.requests.lock().unwrap().len(), 1);
    assert_eq!(selected.searches.lock().unwrap().len(), 1);
}

const TRIP_DETAILS: [&str; 6] = [
    "the train to the coast was late",
    "she packed watercolours and a sketchbook",
    "a museum of old maps closed early",
    "her sister joined for the weekend hike",
    "the hostel served pancakes every morning",
    "rain cancelled the boat tour twice",
];

fn selection(ids: &[String]) -> String {
    json!({
        "version": 1, "logical_input_sequence": 1, "context_markdown": "", "memory_ids": ids,
        "block_ids": [], "warnings": [], "estimated_tokens": 0, "omission_reason": "",
        "candidate_pack_hash": "", "output_hash": "",
    })
    .to_string()
}

#[test]
fn local_selection_resolves_only_the_offered_names_to_stored_evidence() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new(&selection(&["m2".into()]));
    let runtime = runtime_with(
        home.path(),
        cwd.path(),
        Some(runner.clone()),
        MemoryCoordinatorSettings {
            enabled: true,
            model: "llama/qwen".into(),
            pre_search: false,
            ..Default::default()
        },
    );
    let entries: Vec<_> = TRIP_DETAILS
        .iter()
        .map(|detail| {
            let text = format!("Caroline mentioned her trip: {detail}");
            (add_active(&runtime, &text, MemoryType::Episodic), text)
        })
        .collect();
    let recall = |n| {
        runtime
            .coordinator()
            .augment(
                n,
                n,
                &Default::default(),
                &[Message::user_text("Describe Caroline's trip")],
                None,
            )
            .unwrap()
    };
    let result = recall(1);
    let payload: Value =
        serde_json::from_str(&runner.requests.lock().unwrap()[0].stdin_payload).unwrap();
    let offered = &payload["candidates"][1];
    assert_eq!(offered["id"], "m2");
    let (id, text) = entries
        .iter()
        .find(|(_, text)| offered["content"] == *text)
        .unwrap();
    assert!(!result.used_deterministic_fallback);
    assert_eq!(result.contribution.memory_ids, std::slice::from_ref(id));
    assert!(result.contribution.context_markdown.contains(text));
    assert_eq!(
        runtime
            .store()
            .get(&runtime.scope(), id)
            .unwrap()
            .access_count,
        1
    );

    // A real ID copied from prose and an out-of-pack alias both fail closed.
    for (n, forged) in [(2, id.clone()), (3, "m100".into())] {
        *runner.output.lock().unwrap() = selection(&[forged]);
        let result = recall(n);
        assert!(result.used_deterministic_fallback);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|s| s.contains("out-of-scope"))
        );
    }
}

#[test]
fn pre_search_queries_widen_recall_and_gather_condenses_a_larger_set() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new("");
    let runtime = runtime(home.path(), cwd.path(), Some(runner.clone()));
    // Six memories match the user's words; the answer shares none of them.
    for detail in TRIP_DETAILS {
        add_active(
            &runtime,
            &format!("Caroline mentioned her trip: {detail}"),
            MemoryType::Episodic,
        );
    }
    let answer = add_active(
        &runtime,
        "Moved to Lisbon in spring for a design job",
        MemoryType::Episodic,
    );
    *runner.search_output.lock().unwrap() =
        "```json\n{\"version\":1,\"queries\":[\"Lisbon moved city\"]}\n```".into();
    *runner.output.lock().unwrap() = selection(std::slice::from_ref(&answer));
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("Where did Caroline go after her trip?")],
            None,
        )
        .unwrap();
    assert_eq!(augmentation.search_queries, ["Lisbon moved city"]);
    assert_eq!(augmentation.gathered_candidate_count, 7);
    let search: Value =
        serde_json::from_str(&runner.searches.lock().unwrap()[0].stdin_payload).unwrap();
    assert_eq!(search["prompt_version"], "memory-presearch-v1");
    assert!(
        search.get("candidates").is_none(),
        "pre-search sees no memory"
    );
    let child: Value =
        serde_json::from_str(&runner.requests.lock().unwrap()[0].stdin_payload).unwrap();
    let offered: Vec<&str> = child["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|candidate| candidate["id"].as_str().unwrap())
        .collect();
    assert_eq!(offered.len(), 7);
    assert!(offered.contains(&answer.as_str()));
    assert!(!augmentation.used_deterministic_fallback);
    assert_eq!(augmentation.contribution.memory_ids, [answer]);
    let text = augmentation.message.unwrap();
    let Message::User { content, .. } = &text else {
        panic!("memory message is user-role");
    };
    assert!(content.plain_text().contains("Moved to Lisbon"));
    let receipts = runtime
        .store()
        .session_events(&runtime.scope(), "recall_receipt", 10, 0)
        .unwrap();
    let receipt: Value = serde_json::from_str(&receipts[0].payload_json).unwrap();
    assert_eq!(receipt["search_queries"], json!(["Lisbon moved city"]));
}

#[test]
fn pre_search_and_gather_can_be_turned_off() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new("");
    let runtime = runtime_with(
        home.path(),
        cwd.path(),
        Some(runner.clone()),
        MemoryCoordinatorSettings {
            enabled: true,
            model: "test/selector".into(),
            pre_search: false,
            gather: false,
            ..Default::default()
        },
    );
    for detail in TRIP_DETAILS {
        add_active(
            &runtime,
            &format!("Caroline mentioned her trip: {detail}"),
            MemoryType::Episodic,
        );
    }
    *runner.output.lock().unwrap() = selection(&[]);
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("Caroline trip")],
            None,
        )
        .unwrap();
    assert!(runner.searches.lock().unwrap().is_empty());
    assert!(augmentation.search_queries.is_empty());
    assert_eq!(augmentation.gathered_candidate_count, 4);
}

#[test]
fn failed_pre_search_still_recalls_the_user_message() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new("{\"surprise\": true}");
    *runner.search_output.lock().unwrap() = "I think you should search for Lisbon".into();
    let runtime = runtime(home.path(), cwd.path(), Some(runner.clone()));
    add_active(
        &runtime,
        "The deploy target is staging",
        MemoryType::Semantic,
    );
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("what is the deploy target")],
            None,
        )
        .unwrap();
    assert!(augmentation.search_queries.is_empty());
    assert!(
        augmentation
            .diagnostics
            .iter()
            .any(|line| line.starts_with("memory pre-search output was rejected"))
    );
    assert!(augmentation.message.is_some());
}

#[test]
fn a_runner_for_other_tasks_does_not_enable_the_prehandler() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new("");
    let runtime = runtime_with(
        home.path(),
        cwd.path(),
        Some(runner.clone()),
        MemoryCoordinatorSettings {
            enabled: true,
            ..Default::default()
        },
    );
    let id = add_active(&runtime, "Use ripgrep", MemoryType::Procedural);
    let result = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("ripgrep")],
            None,
        )
        .unwrap();
    assert_eq!(result.contribution.memory_ids, [id]);
    assert!(runner.searches.lock().unwrap().is_empty());
    assert!(runner.requests.lock().unwrap().is_empty());
}

#[test]
fn without_a_runner_recall_stays_deterministic() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runtime = runtime(home.path(), cwd.path(), None);
    for detail in TRIP_DETAILS {
        add_active(
            &runtime,
            &format!("Caroline mentioned her trip: {detail}"),
            MemoryType::Episodic,
        );
    }
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("Caroline trip")],
            None,
        )
        .unwrap();
    assert!(augmentation.search_queries.is_empty());
    assert_eq!(augmentation.gathered_candidate_count, 4);
    assert_eq!(augmentation.contribution.memory_ids.len(), 4);
}

#[test]
fn rejected_prehandler_output_falls_back_deterministically() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runner = FakeRunner::new("{\"surprise\": true}");
    let runtime = runtime(home.path(), cwd.path(), Some(runner));
    add_active(
        &runtime,
        "The deploy target is staging",
        MemoryType::Semantic,
    );
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text("what is the deploy target")],
            None,
        )
        .unwrap();
    assert!(augmentation.used_isolated_agent);
    assert!(augmentation.used_deterministic_fallback);
    assert!(augmentation.message.is_some());
    assert!(
        augmentation
            .diagnostics
            .iter()
            .any(|line| line.starts_with("memory pre-handler output was rejected: memory pre-handler result contains unknown field 'surprise'"))
    );
}

#[test]
fn insertion_helper_targets_newest_user_message() {
    let mut messages = vec![
        Message::user_text("a"),
        Message::Assistant(AssistantMessage::default()),
        Message::user_text("b"),
    ];
    insert_before_current_user(&mut messages, Message::user_text("memory"));
    assert!(
        matches!(&messages[2], Message::User { content, .. } if content.plain_text() == "memory")
    );
}

#[derive(Default)]
struct RecordingHooks {
    processed: Mutex<Vec<(usize, usize)>>,
}

impl CaptureHooks for RecordingHooks {
    fn post_process(&self, _scope: &MemoryScope) -> Result<()> {
        Ok(())
    }

    fn candidates_captured(
        &self,
        _scope: &MemoryScope,
        _turn: u64,
        extracted: usize,
        inserted: usize,
    ) {
        self.processed.lock().unwrap().push((extracted, inserted));
    }
}

fn episode() -> Vec<Message> {
    vec![
        Message::user_text("We decided to use SQLite for the cache layer."),
        Message::Assistant(AssistantMessage {
            content: vec![
                ContentBlock::text("Understood."),
                ContentBlock::ToolCall {
                    id: "1".into(),
                    name: "bash".into(),
                    arguments: json!({}),
                },
            ],
            ..Default::default()
        }),
        Message::ToolResult(ToolResultMessage {
            tool_call_id: "1".into(),
            tool_name: "bash".into(),
            content: vec![ContentBlock::text("ok")],
            is_error: false,
            details: None,
            timestamp: None,
        }),
    ]
}

#[test]
fn capture_worker_ingests_attributes_and_cleans_spool() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let hooks = Arc::new(RecordingHooks::default());
    let runtime = MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.path().into(),
        cwd: cwd.path().into(),
        session: "s1".into(),
        capture_hooks: Some(hooks.clone()),
        ..Default::default()
    })
    .unwrap();
    let procedure = add_active(
        &runtime,
        "Procedure: steps to deploy",
        MemoryType::Procedural,
    );
    runtime.note_recall(4, std::slice::from_ref(&procedure));
    runtime.enqueue_completed_episode(
        &episode(),
        "qt-session://s1/rpc-episode/1",
        CompletedEpisodeMetadata {
            ok: true,
            turn_index: 4,
            tool_request_count: 1,
            ..Default::default()
        },
    );
    assert!(runtime.wait_for_capture_idle(Duration::from_secs(10)));
    let scope = runtime.scope();
    let durable = durable_memory_scope(scope.clone());
    let captured = runtime
        .store()
        .query(
            &durable,
            &MemoryQuery {
                statuses: vec![MemoryStatus::Candidate],
                policy: RecallPolicy::Strict,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(
        captured[0].content,
        "We decided to use SQLite for the cache layer."
    );
    assert_eq!(captured[0].memory_type, MemoryType::Decision);
    let evidence = runtime
        .reviews()
        .captured_evidence(&captured[0].id)
        .unwrap()
        .unwrap();
    assert!(evidence.contains("We decided to use SQLite"));
    assert!(evidence.contains("Understood."));
    let other = MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.path().into(),
        cwd: cwd.path().into(),
        initial_scope: Some(MemoryScope {
            session: "different".into(),
            ..scope.clone()
        }),
        background_processing: false,
        ..Default::default()
    })
    .unwrap();
    assert!(
        other
            .reviews()
            .captured_evidence(&captured[0].id)
            .unwrap()
            .is_none()
    );
    assert!(captured[0].tags.contains(&"processed:decision".to_string()));
    assert_eq!(*hooks.processed.lock().unwrap(), vec![(1, 1)]);
    let store = runtime.store();
    let receipt: Value = serde_json::from_str(
        &store
            .session_events(&scope, "completed_episode_receipt", 10, 0)
            .unwrap()[0]
            .payload_json,
    )
    .unwrap();
    assert_eq!(receipt["stored_candidate_count"], 1);
    let attribution: Value = serde_json::from_str(
        &store
            .session_events(&scope, "recall_attribution", 10, 0)
            .unwrap()[0]
            .payload_json,
    )
    .unwrap();
    assert_eq!(attribution["attribution"], "positive");
    assert_eq!(store.get(&scope, &procedure).unwrap().success_count, 1);
    let spool = home.path().join("memory").join("capture_pending");
    assert_eq!(std::fs::read_dir(&spool).unwrap().count(), 0);
    let episode_event: Value = serde_json::from_str(
        &store
            .session_events(&scope, "completed_episode", 10, 0)
            .unwrap()[0]
            .payload_json,
    )
    .unwrap();
    assert_eq!(episode_event["outcome_kind"], "completed");
    assert!(
        episode_event["content"]
            .as_str()
            .unwrap()
            .starts_with("## user\n\nWe decided")
    );

    // The same episode is deduplicated.
    runtime.enqueue_completed_episode(
        &episode(),
        "qt-session://s1/rpc-episode/1",
        Default::default(),
    );
    assert!(runtime.wait_for_capture_idle(Duration::from_secs(10)));
    assert_eq!(
        store
            .session_events(&scope, "completed_episode_receipt", 10, 0)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .query(
                &durable,
                &MemoryQuery {
                    statuses: vec![MemoryStatus::Candidate],
                    policy: RecallPolicy::Strict,
                    ..Default::default()
                }
            )
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn spooled_episodes_are_recovered_after_restart() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let scope = derive_runtime_memory_scope(cwd.path(), "s1", "");
    let spool = home.path().join("memory").join("capture_pending");
    std::fs::create_dir_all(&spool).unwrap();
    let payload = json!({
        "deduplication_key": "k1", "source_uri": "qt-session://s1/rpc-episode/9",
        "content": "## user\n\nRoot cause was a stale lock file.\n",
        "scope": {"kind": "exact", "user": scope.user, "project": scope.project,
                  "repository": scope.repository, "branch": scope.branch, "session": "s1"},
        "ok": true, "turn_index": 9,
    });
    std::fs::write(spool.join("k1.json"), payload.to_string()).unwrap();
    std::fs::write(spool.join("ignored.txt"), "x").unwrap();
    let runtime = MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.path().into(),
        cwd: cwd.path().into(),
        session: "s1".into(),
        ..Default::default()
    })
    .unwrap();
    assert!(runtime.wait_for_capture_idle(Duration::from_secs(10)));
    assert!(!spool.join("k1.json").exists());
    let captured = runtime
        .store()
        .query(
            &durable_memory_scope(scope),
            &MemoryQuery {
                text: "stale lock".into(),
                statuses: vec![MemoryStatus::Candidate],
                policy: RecallPolicy::Strict,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].memory_type, MemoryType::Bug);
}

#[test]
fn recovery_uses_receipts_beyond_ten_thousand_events_without_replaying_them() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let scope = workspace_memory_scope(cwd.path());
    let store = qt_memory::store::MemoryStore::open(home.path()).unwrap();
    let database = store.path().to_path_buf();
    drop(store);
    let mut connection = Connection::open(database).unwrap();
    let transaction = connection.transaction().unwrap();
    let scope_key = scope_key(&scope).unwrap();
    let insert = |id: &str, event_type: &str, payload: String, timestamp: i64, dedup: &str| {
        transaction.execute(
            "INSERT INTO session_events(id,scope_key,event_type,source,payload_json,created_at,deduplication_key) VALUES(?,?,?,?,?,?,?)",
            params![id, scope_key, event_type, "qt:test", payload, timestamp, dedup],
        ).unwrap();
    };
    let episode = |key: &str| {
        json!({
            "content": "## user\n\nWe decided to use SQLite for the cache layer.",
            "source_uri": format!("qt-session://s1/{key}"),
        })
        .to_string()
    };
    insert(
        "episode-current",
        "completed_episode",
        episode("current"),
        1,
        "current-receipt",
    );
    insert(
        "episode-legacy",
        "completed_episode",
        episode("legacy"),
        1,
        "legacy-receipt",
    );
    insert(
        "episode-outstanding",
        "completed_episode",
        episode("outstanding"),
        1,
        "outstanding",
    );
    insert(
        "receipt-current",
        "completed_episode_receipt",
        json!({"completed_episode_id": "episode-current"}).to_string(),
        1,
        "current-receipt",
    );
    // Pre-dedup stores only linked a receipt through its payload.
    insert(
        "receipt-legacy",
        "completed_episode_receipt",
        json!({"completed_episode_id": "episode-legacy", "deduplication_key": "legacy-receipt"})
            .to_string(),
        1,
        "",
    );
    for index in 0..10_001 {
        insert(
            &format!("later-receipt-{index}"),
            "completed_episode_receipt",
            "{}".into(),
            2,
            &format!("later-receipt-key-{index}"),
        );
    }
    transaction.commit().unwrap();

    let hooks = Arc::new(RecordingHooks::default());
    let runtime = MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.path().into(),
        cwd: cwd.path().into(),
        session: "s1".into(),
        capture_hooks: Some(hooks.clone()),
        ..Default::default()
    })
    .unwrap();
    assert!(runtime.wait_for_capture_idle(Duration::from_secs(10)));
    assert_eq!(hooks.processed.lock().unwrap().len(), 1);
    assert!(
        runtime
            .store()
            .session_events(&scope, "capture_recovery", 10, 0)
            .unwrap()
            .iter()
            .any(|event| event.payload_json.contains("episode-outstanding"))
    );
    assert!(
        runtime
            .store()
            .session_events(&scope, "completed_episode_receipt", 10_100, 0)
            .unwrap()
            .iter()
            .any(|event| event.deduplication_key == "outstanding"
                && event.payload_json.contains("episode-outstanding"))
    );
}

#[test]
fn episode_text_renders_roles_tools_and_bounds() {
    let text = episode_text(&episode(), 32000);
    assert_eq!(
        text,
        "## user\n\nWe decided to use SQLite for the cache layer.\n\n## assistant\n\nUnderstood.\n\nTool call: bash\n## tool\n\nTool result: bash (success)\n\"ok\"\n\n"
    );
    assert_eq!(episode_text(&episode(), 10).len(), 10);
}

#[test]
fn foreground_and_idle_tracking() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runtime = runtime(home.path(), cwd.path(), None);
    runtime.set_foreground_active(true);
    assert_eq!(runtime.idle_for(), Duration::ZERO);
    runtime.set_foreground_active(false);
    std::thread::sleep(Duration::from_millis(20));
    assert!(runtime.idle_for() >= Duration::from_millis(20));
    assert_eq!(runtime.dreaming_status().pending_runs, 0);
    assert!(
        !runtime.enqueue_dream_cycle("manual"),
        "no Dreaming controls installed"
    );
    runtime.set_session_context("s2", "s2");
    assert_eq!(runtime.session_context(), ("s2".into(), "s2".into()));
    // The session is not a scope dimension: every session and front end
    // shares the working tree's scope.
    assert_eq!(runtime.scope(), workspace_memory_scope(cwd.path()));
    runtime.record_lifecycle_event("session_start", "qt:harness", "{\"reason\":\"new\"}", "");
    assert_eq!(
        runtime
            .store()
            .session_events(&runtime.scope(), "session_start", 10, 0)
            .unwrap()
            .len(),
        1
    );
}

fn git_checkout(dir: &std::path::Path) -> std::path::PathBuf {
    let root = dir.join("proj");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    root
}

fn manual(content: &str) -> MemoryWrite {
    MemoryWrite {
        content: content.into(),
        status: MemoryStatus::Hypothesis,
        source: "user:rpc".into(),
        provenance: Provenance {
            source_type: SourceType::Manual,
            created_by: "user".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn every_session_and_the_memory_cli_share_the_working_tree_scope() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = git_checkout(dir.path());
    // An RPC/print runtime (one session) remembers a memory...
    let rpc = runtime(home.path(), &root, None);
    rpc.set_session_context("rpc-session", "rpc-session");
    let id = rpc
        .memories()
        .remember(&rpc.scope(), manual("Deploys use blue-green switching."))
        .unwrap();
    drop(rpc);
    // ...the desktop app (another session, opened in a subdirectory) and
    // `qt memory` (no session) derive the same scope and count it.
    let app = MemoryRuntime::new(MemoryRuntimeOptions {
        agent_home: home.path().into(),
        cwd: root.join("src"),
        session: "app-session".into(),
        agent: "app-session".into(),
        ..Default::default()
    })
    .unwrap();
    app.set_session_context("app-session", "app-session");
    let cli = qt_memory::cli::command_scope(&root, false);
    assert_eq!(app.scope(), cli);
    assert_eq!(app.scope(), workspace_memory_scope(&root));
    assert!(app.scope().session.is_empty() && app.scope().agent.is_empty());
    assert_eq!(app.statistics().unwrap().memory_entries, 1);
    assert_eq!(app.memory_count().unwrap(), 1);
    assert_eq!(app.store().get(&cli, &id).unwrap().id, id);
}

#[test]
fn per_session_scopes_of_the_working_tree_are_adopted_on_open() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = git_checkout(dir.path());
    let other = dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let store = qt_memory::store::MemoryStore::open(home.path()).unwrap();
    // What earlier builds wrote: the session id as session and agent.
    let legacy = derive_runtime_memory_scope(&root, "old-session", "old-session");
    let stranded = store
        .add(&legacy, manual("Stranded in a session scope."))
        .unwrap();
    // Not ours to move: another working tree, and a worker-style scope.
    let foreign = derive_runtime_memory_scope(&other, "old-session", "old-session");
    let foreign_id = store.add(&foreign, manual("Another tree.")).unwrap();
    let worker = derive_runtime_memory_scope(&root, "old-session", "reviewer");
    let worker_id = store.add(&worker, manual("A worker scope.")).unwrap();
    drop(store);

    let runtime = runtime(home.path(), &root, None);
    let workspace = workspace_memory_scope(&root);
    let moved = runtime.store().get(&workspace, &stranded).unwrap();
    assert_eq!(moved.scope, workspace);
    assert_eq!(runtime.statistics().unwrap().memory_entries, 1);
    assert_eq!(runtime.store().size(&legacy).unwrap(), 0);
    assert_eq!(
        runtime.store().get(&foreign, &foreign_id).unwrap().scope,
        foreign
    );
    assert_eq!(
        runtime.store().get(&worker, &worker_id).unwrap().scope,
        worker
    );
    // Idempotent.
    assert_eq!(runtime.store().adopt_session_scopes(&workspace).unwrap(), 0);
}

#[test]
fn long_memories_are_excerpted_into_the_context_instead_of_dropped() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let runtime = runtime(home.path(), cwd.path(), None);
    // A conversation-sized memory, far larger than the 4000-token pack, with
    // the relevant line in the middle.
    let filler = "We chatted about the weather and weekend plans. ".repeat(250);
    let content = format!(
        "{filler}Melanie said the pottery class she signed up for starts on 14 July. {filler}"
    );
    assert!(content.len() > 20_000);
    let id = add_active(&runtime, &content, MemoryType::Episodic);
    let augmentation = runtime
        .coordinator()
        .augment(
            1,
            1,
            &Default::default(),
            &[Message::user_text(
                "When does Melanie's pottery class start?",
            )],
            None,
        )
        .unwrap();
    let contribution = &augmentation.contribution;
    assert_eq!(contribution.memory_ids, [id], "{contribution:?}");
    assert!(contribution.omission_reason.is_empty());
    assert!(
        contribution.context_markdown.contains("pottery class")
            && contribution.context_markdown.contains("14 July"),
        "the excerpt keeps the part that answers the question"
    );
    assert!(contribution.estimated_tokens <= 4000);
}
