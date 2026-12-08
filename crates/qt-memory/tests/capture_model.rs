//! Optional capture model and configurable memory child prompts.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use qt_core::message::{AssistantMessage, ContentBlock, Message};
use qt_memory::isolated::{IsolatedAgentRequest, IsolatedAgentResult, IsolatedAgentRunner};
use qt_memory::*;
use serde_json::Value;

/// Answers every child with `output` and records the requests.
struct ScriptedRunner {
    output: String,
    requests: Mutex<Vec<IsolatedAgentRequest>>,
}

impl ScriptedRunner {
    fn new(output: &str) -> Arc<Self> {
        Arc::new(Self {
            output: output.into(),
            requests: Mutex::new(Vec::new()),
        })
    }
}

impl IsolatedAgentRunner for ScriptedRunner {
    fn run(&self, request: &IsolatedAgentRequest) -> Result<IsolatedAgentResult> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(IsolatedAgentResult {
            final_output: self.output.clone(),
            ..Default::default()
        })
    }
}

struct Env {
    home: tempfile::TempDir,
    cwd: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            cwd: tempfile::tempdir().unwrap(),
        }
    }

    fn runtime(
        &self,
        runner: Arc<ScriptedRunner>,
        configure: impl FnOnce(&mut MemoryRuntimeOptions),
    ) -> MemoryRuntime {
        let mut options = MemoryRuntimeOptions {
            agent_home: self.home.path().into(),
            cwd: self.cwd.path().into(),
            runner: Some(runner),
            ..Default::default()
        };
        configure(&mut options);
        MemoryRuntime::new(options).unwrap()
    }
}

fn episode() -> Vec<Message> {
    vec![
        Message::user_text("We decided to use SQLite for the cache layer."),
        Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::text(
                "Done. The flaky test was caused by a shared temp dir.",
            )],
            ..Default::default()
        }),
    ]
}

fn capture(runtime: &MemoryRuntime) -> (Vec<MemoryEntry>, Vec<Value>) {
    runtime.enqueue_completed_episode(
        &episode(),
        "qt-session://s1/episode/1",
        CompletedEpisodeMetadata {
            ok: true,
            turn_index: 1,
            ..Default::default()
        },
    );
    assert!(runtime.wait_for_capture_idle(Duration::from_secs(10)));
    let scope = runtime.scope();
    let candidates = runtime
        .store()
        .query(
            &durable_memory_scope(scope.clone()),
            &MemoryQuery {
                statuses: vec![MemoryStatus::Candidate],
                policy: RecallPolicy::Strict,
                ..Default::default()
            },
        )
        .unwrap();
    let receipts = runtime
        .store()
        .session_events(&scope, "memory_capture_receipt", 10, 0)
        .unwrap()
        .iter()
        .map(|event| serde_json::from_str(&event.payload_json).unwrap())
        .collect();
    (candidates, receipts)
}

const REPLY: &str = r#"{"version":1,"candidates":[
 {"content":"Flaky tests came from a shared temp directory; give each test its own tempdir","type":"bug","confidence":0.85},
 {"content":"Unsure about the cache size","type":"observation","confidence":0.2}
]}"#;

#[test]
fn capture_model_candidates_replace_keyword_extraction() {
    let env = Env::new();
    let runner = ScriptedRunner::new(REPLY);
    let runtime = env.runtime(runner.clone(), |options| {
        options.capture_model = "llama/capture".into();
        options.capture_max_model_input_tokens = 500;
        options.capture_model_discovery_roots = vec!["/models".into()];
    });
    let (candidates, receipts) = capture(&runtime);
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    let candidate = &candidates[0];
    assert!(candidate.content.starts_with("Flaky tests came from"));
    assert_eq!(candidate.memory_type, MemoryType::Bug);
    assert_eq!(candidate.confidence, 0.85);
    for tag in ["capture:model", "episode", "processed:bug"] {
        assert!(candidate.tags.contains(&tag.to_string()), "{tag}");
    }
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["candidate_count"], 1);
    assert_eq!(receipts[0]["fallback"], "none");
    assert_eq!(receipts[0]["custom_prompt"], false);

    let requests = runner.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert!(
        request
            .environment
            .contains(&("QT_MEMORY_CAPTURE".into(), "1".into()))
    );
    let arguments = &request.arguments;
    let after = |flag: &str| {
        arguments
            .iter()
            .position(|argument| argument == flag)
            .map(|index| arguments[index + 1].clone())
    };
    assert_eq!(
        after("--system-prompt").as_deref(),
        Some(qt_memory::capture_model::SYSTEM_PROMPT)
    );
    assert_eq!(after("--model").as_deref(), Some("llama/capture"));
    assert_eq!(after("--discover-local-models").as_deref(), Some("/models"));
    for flag in ["--no-tools", "--no-memory", "--no-session"] {
        assert!(arguments.iter().any(|argument| argument == flag), "{flag}");
    }
    let payload: Value = serde_json::from_str(&request.stdin_payload).unwrap();
    assert_eq!(payload["prompt_version"], "memory-capture-v1");
    assert!(
        payload["episode"]
            .as_str()
            .unwrap()
            .contains("SQLite for the cache layer")
    );
}

#[test]
fn rejected_capture_output_falls_back_or_skips() {
    let env = Env::new();
    let runner = ScriptedRunner::new("I could not decide.");
    let runtime = env.runtime(runner, |options| {
        options.capture_model = "llama/capture".into();
    });
    let (candidates, receipts) = capture(&runtime);
    // Fail-open: the keyword extractor's decision line.
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        candidates[0].content,
        "We decided to use SQLite for the cache layer."
    );
    assert_eq!(receipts[0]["fallback"], "keyword");
    assert!(
        receipts[0]["error"]
            .as_str()
            .unwrap()
            .starts_with("model output rejected by capture protocol")
    );

    let env = Env::new();
    let runtime = env.runtime(ScriptedRunner::new("not json"), |options| {
        options.capture_model = "llama/capture".into();
        options.capture_fail_open = false;
    });
    let (candidates, receipts) = capture(&runtime);
    assert!(candidates.is_empty());
    assert_eq!(receipts[0]["fallback"], "skipped");
}

#[test]
fn without_a_capture_model_no_child_runs() {
    let env = Env::new();
    let runner = ScriptedRunner::new(REPLY);
    let runtime = env.runtime(runner.clone(), |_| {});
    let (candidates, receipts) = capture(&runtime);
    assert_eq!(candidates.len(), 1);
    assert!(receipts.is_empty());
    assert!(runner.requests.lock().unwrap().is_empty());
}

#[test]
fn configured_prompts_reach_the_children() {
    let env = Env::new();
    let runner = ScriptedRunner::new(r#"{"version":1,"candidates":[]}"#);
    let runtime = env.runtime(runner.clone(), |options| {
        options.capture_model = "llama/capture".into();
        options.capture_system_prompt = "Custom capture prompt".into();
    });
    let (candidates, receipts) = capture(&runtime);
    assert!(candidates.is_empty());
    assert_eq!(receipts[0]["custom_prompt"], true);
    assert!(
        runner.requests.lock().unwrap()[0]
            .arguments
            .contains(&"Custom capture prompt".to_string())
    );

    let coordinator = |system_prompt: &str| {
        let runtime = env.runtime(ScriptedRunner::new(""), |options| {
            options.coordinator = MemoryCoordinatorSettings {
                enabled: true,
                system_prompt: system_prompt.into(),
                pre_search_prompt: "Custom search prompt".into(),
                ..Default::default()
            };
        });
        (
            runtime.coordinator().child_arguments(),
            runtime.coordinator().relevance_prompt().to_string(),
            runtime.coordinator().pre_search_prompt().to_string(),
        )
    };
    let (arguments, relevance, search) = coordinator("Custom relevance prompt");
    assert!(arguments.contains(&"Custom relevance prompt".to_string()));
    assert_eq!(relevance, "Custom relevance prompt");
    assert_eq!(search, "Custom search prompt");
    let (arguments, relevance, _) = coordinator("");
    assert!(arguments.contains(&qt_memory::prehandler::SYSTEM_PROMPT.to_string()));
    assert_eq!(relevance, qt_memory::prehandler::SYSTEM_PROMPT);
}
