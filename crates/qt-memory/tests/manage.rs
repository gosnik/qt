//! Memory management actions: `memory_show`, `memory_list`, `memory_update`
//! and `memory_supersede` through the tools, RPC and `/memory`.

use std::sync::Arc;

use qt_core::tools::{MutationPolicy, MutationQueue, Tool, ToolContext};
use qt_memory::rpc::{RpcMemoryCommand, RpcMemoryContext, handle_memory_rpc};
use qt_memory::settings::MemorySettings;
use qt_memory::slash::{SlashMemoryContext, memory_slash_command};
use qt_memory::tools::memory_tools;
use qt_memory::*;
use serde_json::{Value, json};

struct Env {
    home: tempfile::TempDir,
    cwd: tempfile::TempDir,
    runtime: Arc<MemoryRuntime>,
}

impl Env {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        let runtime = Arc::new(
            MemoryRuntime::new(MemoryRuntimeOptions {
                agent_home: home.path().into(),
                cwd: cwd.path().into(),
                ..Default::default()
            })
            .unwrap(),
        );
        Self { home, cwd, runtime }
    }

    fn tool(&self, name: &str) -> Arc<dyn Tool> {
        memory_tools(&self.runtime, |tool| tool == name)
            .into_iter()
            .next()
            .unwrap()
    }

    async fn call(&self, name: &str, args: Value) -> (bool, Value, String) {
        let output = self
            .tool(name)
            .execute(args, ToolContext::new(self.cwd.path()))
            .await;
        (
            output.is_error,
            output.details.clone().unwrap_or(Value::Null),
            output.text_content(),
        )
    }

    fn remember(&self, content: &str, status: MemoryStatus, created_by: &str) -> String {
        self.runtime
            .memories()
            .remember(
                &self.runtime.scope(),
                MemoryWrite {
                    content: content.into(),
                    memory_type: MemoryType::Decision,
                    status,
                    source: "test".into(),
                    provenance: Provenance {
                        source_type: SourceType::Manual,
                        created_by: created_by.into(),
                        ..Default::default()
                    },
                    tags: vec!["deploy".into()],
                    ..Default::default()
                },
            )
            .unwrap()
    }
}

#[tokio::test]
async fn tools_show_list_update_and_supersede() {
    let env = Env::new();
    let draft = env.remember(
        "Deploys use rolling updates",
        MemoryStatus::Hypothesis,
        "agent",
    );
    let trusted = env.remember("Releases are tagged vX.Y.Z", MemoryStatus::Active, "user");

    // list: both live memories, newest first, filters and paging.
    let (error, listed, _) = env.call("memory_list", json!({})).await;
    assert!(!error);
    assert_eq!(listed["count"], 2);
    assert_eq!(listed["has_more"], false);
    let (_, filtered, _) = env
        .call("memory_list", json!({"statuses": ["active"], "limit": 1}))
        .await;
    assert_eq!(filtered["count"], 1);
    assert_eq!(filtered["memories"][0]["id"], trusted);
    let (_, paged, _) = env.call("memory_list", json!({"limit": 1})).await;
    assert_eq!(paged["has_more"], true);
    let (_, searched, _) = env
        .call("memory_list", json!({"query": "rolling updates"}))
        .await;
    assert_eq!(searched["count"], 1);
    assert_eq!(searched["memories"][0]["id"], draft);
    let (error, _, text) = env.call("memory_list", json!({"limit": 0})).await;
    assert!(error);
    assert_eq!(text, "limit must be from 1 to 100");
    let (error, _, text) = env
        .call("memory_list", json!({"statuses": ["bogus"]}))
        .await;
    assert!(error);
    assert_eq!(text, "unknown memory status: bogus");

    // update: content, type and tags of a hypothesis, with revision and audit.
    let (error, updated, text) = env
        .call(
            "memory_update",
            json!({
                "id": draft, "content": "Deploys use blue-green switches", "type": "constraint",
                "add_tags": ["ops"], "remove_tags": ["deploy"], "reason": "corrected by user",
            }),
        )
        .await;
    assert!(!error, "{text}");
    assert_eq!(updated["updated"], true);
    assert_eq!(updated["changed"], json!(["content", "type", "tags"]));
    let tags = updated["memory"]["tags"].as_array().unwrap();
    assert!(tags.contains(&json!("ops")));
    assert!(tags.contains(&json!("type:constraint")));
    assert!(!tags.contains(&json!("type:decision")));
    assert!(!tags.contains(&json!("deploy")));
    assert_eq!(updated["memory"]["type"], "constraint");
    let audit = env
        .runtime
        .store()
        .audit_events(&env.runtime.scope(), 10)
        .unwrap();
    assert!(audit.iter().any(|event| event.action == "memory.update"
        && event.actor == "agent:tool"
        && event.reason == "corrected by user"));

    // An unchanged edit reports updated=false.
    let (_, same, _) = env
        .call(
            "memory_update",
            json!({"id": draft, "add_tags": ["ops"], "reason": "noop"}),
        )
        .await;
    assert_eq!(same["updated"], false);

    // Secrets in edited content are redacted and tagged.
    let (_, redacted, _) = env
        .call(
            "memory_update",
            json!({"id": draft, "content": "token is sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789", "reason": "x"}),
        )
        .await;
    assert!(
        !redacted["memory"]["content"]
            .as_str()
            .unwrap()
            .contains("abcdefghijklmnop")
    );
    assert!(
        redacted["memory"]["tags"]
            .as_array()
            .unwrap()
            .contains(&json!("security:redacted"))
    );

    // Refusals: trusted body, reserved tags, missing reason, empty edit.
    let (error, _, text) = env
        .call(
            "memory_update",
            json!({"id": trusted, "content": "changed", "reason": "x"}),
        )
        .await;
    assert!(error);
    assert!(text.starts_with("content and type of a active memory cannot be edited"));
    let (error, confidence, _) = env
        .call(
            "memory_update",
            json!({"id": trusted, "confidence": 0.9, "reason": "seen in CI"}),
        )
        .await;
    assert!(!error);
    assert_eq!(confidence["changed"], json!(["confidence"]));
    let (error, _, text) = env
        .call(
            "memory_update",
            json!({"id": draft, "remove_tags": ["type:constraint"], "reason": "x"}),
        )
        .await;
    assert!(error);
    assert_eq!(
        text,
        "tag type:constraint is managed by memory policy and cannot be added or removed"
    );
    let (error, _, text) = env
        .call("memory_update", json!({"id": draft, "confidence": 0.2}))
        .await;
    assert!(error);
    assert_eq!(text, "reason is required");
    let (error, _, _) = env
        .call("memory_update", json!({"id": draft, "reason": "x"}))
        .await;
    assert!(error);

    // show: entry plus revisions, newest first.
    let (error, shown, _) = env.call("memory_show", json!({"id": draft})).await;
    assert!(!error);
    assert_eq!(shown["memory"]["id"], draft);
    assert_eq!(shown["revision_count"], 2);
    assert_eq!(shown["revisions"][0]["kind"], "update");
    assert_eq!(
        shown["revisions"][1]["content"],
        "Deploys use rolling updates"
    );
    let (_, limited, _) = env
        .call("memory_show", json!({"id": draft, "revision_limit": 1}))
        .await;
    assert_eq!(limited["revisions"].as_array().unwrap().len(), 1);
    let (error, _, text) = env.call("memory_show", json!({"id": "mem_missing"})).await;
    assert!(error);
    assert_eq!(text, "memory not found in scope");

    // supersede: the draft is replaced by the trusted memory.
    let (error, _, text) = env
        .call(
            "memory_supersede",
            json!({"id": draft, "replacement_id": draft, "reason": "x"}),
        )
        .await;
    assert!(error);
    assert_eq!(text, "memory cannot replace itself");
    let (error, superseded, text) = env
        .call(
            "memory_supersede",
            json!({"id": draft, "replacement_id": trusted, "reason": "duplicate"}),
        )
        .await;
    assert!(!error, "{text}");
    assert_eq!(superseded["memory"]["status"], "superseded");
    assert_eq!(superseded["memory"]["superseded_by"], trusted);
    let (_, live, _) = env.call("memory_list", json!({})).await;
    assert_eq!(live["count"], 1);
    let (_, all, _) = env
        .call("memory_list", json!({"statuses": ["superseded"]}))
        .await;
    assert_eq!(all["memories"][0]["id"], draft);
    let (error, _, text) = env
        .call(
            "memory_update",
            json!({"id": draft, "confidence": 0.1, "reason": "x"}),
        )
        .await;
    assert!(error);
    assert_eq!(text, "memory is superseded and can no longer be edited");
}

#[tokio::test]
async fn mutating_management_tools_wait_for_approval() {
    let env = Env::new();
    let id = env.remember("Use cargo nextest", MemoryStatus::Hypothesis, "agent");
    let queue = Arc::new(MutationQueue::new());
    let ctx = ToolContext::new(env.cwd.path())
        .with_mutation_policy(MutationPolicy::Queue, Arc::clone(&queue));
    let update = env
        .tool("memory_update")
        .execute(
            json!({"id": id, "confidence": 0.8, "reason": "x"}),
            ctx.clone(),
        )
        .await;
    assert_eq!(update.details.unwrap()["status"], "pending_approval");
    let supersede = env
        .tool("memory_supersede")
        .execute(
            json!({"id": id, "replacement_id": "mem_b", "reason": "x"}),
            ctx.clone(),
        )
        .await;
    assert_eq!(supersede.details.unwrap()["status"], "pending_approval");
    let summaries: Vec<String> = queue.pending().into_iter().map(|m| m.summary).collect();
    assert_eq!(
        summaries,
        vec![
            format!("edit memory {id}"),
            format!("supersede memory {id} with mem_b")
        ]
    );
    // Invalid arguments fail before they reach the queue; reads never queue.
    let invalid = env
        .tool("memory_update")
        .execute(
            json!({"id": id, "confidence": 2, "reason": "x"}),
            ctx.clone(),
        )
        .await;
    assert_eq!(invalid.details.unwrap()["status"], "invalid_request");
    let shown = env
        .tool("memory_show")
        .execute(json!({"id": id}), ctx)
        .await;
    assert!(!shown.is_error);
    assert_eq!(queue.pending().len(), 2);
    let entry = env
        .runtime
        .memories()
        .get(&env.runtime.scope(), &id)
        .unwrap();
    assert_eq!(entry.confidence, 0.5);
}

#[test]
fn rpc_management_actions() {
    let env = Env::new();
    let first = env.remember("Lint with clippy", MemoryStatus::Candidate, "agent");
    let second = env.remember(
        "Lint with clippy -D warnings",
        MemoryStatus::Candidate,
        "agent",
    );
    let context = RpcMemoryContext {
        runtime: Some(Arc::clone(&env.runtime)),
        settings: MemorySettings {
            enabled: true,
            ..Default::default()
        },
        agent_home: env.home.path().into(),
        ..Default::default()
    };
    let rpc = |action: &str, params: Value, confirm: bool| {
        handle_memory_rpc(
            &context,
            &RpcMemoryCommand {
                action: action.into(),
                params,
                confirm,
            },
        )
    };
    assert_eq!(rpc("list", json!({}), false).unwrap()["count"], 2);
    assert_eq!(
        rpc("show", json!({"id": first}), false).unwrap()["memory"]["id"],
        first
    );
    let refused = rpc(
        "update",
        json!({"id": first, "confidence": 0.7, "reason": "x"}),
        false,
    )
    .unwrap_err();
    assert_eq!(refused.message, "memory update requires confirm=true");
    let updated = rpc(
        "update",
        json!({"id": first, "confidence": 0.7, "reason": "x"}),
        true,
    )
    .unwrap();
    assert_eq!(updated["memory"]["confidence"], 0.7);
    let refused = rpc(
        "supersede",
        json!({"id": first, "replacement_id": second, "reason": "x"}),
        false,
    )
    .unwrap_err();
    assert_eq!(refused.message, "memory supersede requires confirm=true");
    let superseded = rpc(
        "supersede",
        json!({"id": first, "replacement_id": second, "reason": "narrower"}),
        true,
    )
    .unwrap();
    assert_eq!(superseded["superseded"], true);
    let audit = env
        .runtime
        .store()
        .audit_events(&env.runtime.scope(), 10)
        .unwrap();
    assert!(audit.iter().any(|event| event.actor == "user:rpc"
        && event.action == "memory.lifecycle.superseded"
        && event.reason == "narrower"));
    let missing = rpc("show", json!({}), false).unwrap_err();
    assert_eq!(missing.code, "invalid_argument");
}

#[tokio::test]
async fn slash_management_subcommands() {
    let env = Env::new();
    let first = env.remember("Format with rustfmt", MemoryStatus::Hypothesis, "agent");
    let second = env.remember(
        "Format with cargo fmt --all",
        MemoryStatus::Hypothesis,
        "agent",
    );
    let context = SlashMemoryContext {
        runtime: Some(Arc::clone(&env.runtime)),
        settings: MemorySettings {
            enabled: true,
            ..Default::default()
        },
        agent_home: env.home.path().into(),
        cwd: env.cwd.path().into(),
        workspace_root: env.cwd.path().into(),
        ..Default::default()
    };
    let run = |arguments: String| {
        let context = &context;
        async move { memory_slash_command(context, &arguments).await.lines }
    };
    let listed = run("list rustfmt".into()).await;
    assert_eq!(listed[0], "memory list");
    assert!(listed.iter().any(|line| line.contains(&first)));
    assert!(!listed.iter().any(|line| line.contains(&second)));
    let shown = run(format!("show {first}")).await;
    assert_eq!(shown[0], "memory show");
    assert_eq!(
        run("show".into()).await,
        vec!["usage: /memory show <memory-id>"]
    );

    let updated = run(format!("update {first} content Format with rustfmt 2024")).await;
    assert_eq!(updated[0], "memory update");
    let entry = env
        .runtime
        .memories()
        .get(&env.runtime.scope(), &first)
        .unwrap();
    assert_eq!(entry.content, "Format with rustfmt 2024");
    run(format!("update {first} tag style ci")).await;
    let entry = env
        .runtime
        .memories()
        .get(&env.runtime.scope(), &first)
        .unwrap();
    assert!(entry.tags.contains(&"style".into()) && entry.tags.contains(&"ci".into()));
    assert_eq!(
        run(format!("update {first} confidence 7")).await,
        vec!["memory update failed: confidence must be a number from 0 to 1"]
    );
    assert_eq!(
        run(format!("update {first} colour red")).await,
        vec!["usage: /memory update <memory-id> <content|type|confidence|tag|untag> <value>"]
    );

    let superseded = run(format!("supersede {first} {second} merged")).await;
    assert_eq!(superseded[0], "memory supersede");
    let entry = env
        .runtime
        .memories()
        .get(&env.runtime.scope(), &first)
        .unwrap();
    assert_eq!(entry.status, MemoryStatus::Superseded);
    let again = run(format!("supersede {first} {second}")).await;
    assert_eq!(
        again,
        vec!["memory supersede failed: memory is superseded and cannot be superseded"]
    );
}

#[tokio::test]
async fn show_and_list_stay_in_the_repository_scope() {
    let env = Env::new();
    let scope = env.runtime.scope();
    let add = |scope: &MemoryScope, content: &str| {
        env.runtime
            .store()
            .add(
                scope,
                MemoryWrite {
                    content: content.into(),
                    status: MemoryStatus::Active,
                    ..Default::default()
                },
            )
            .unwrap()
    };
    let exact = add(&scope, "Exact scope note");
    let repository = add(
        &durable_memory_scope(scope.clone()),
        "Repository scope note",
    );
    let mut project_scope = durable_memory_scope(scope.clone());
    project_scope.kind = ScopeKind::Project;
    project_scope.repository.clear();
    project_scope.repository_display.clear();
    project_scope.branch.clear();
    let project = add(&project_scope, "Project scope note");
    let global = add(
        &MemoryScope {
            kind: ScopeKind::GlobalUser,
            user: scope.user.clone(),
            ..Default::default()
        },
        "Global user note",
    );
    // Recall's broad view still reaches the project memory.
    assert!(
        env.runtime
            .memories()
            .get(&scope, &project)
            .is_ok_and(|memory| memory.id == project)
    );

    let (error, listed, _) = env.call("memory_list", json!({})).await;
    assert!(!error);
    let ids: Vec<&str> = listed["memories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|memory| memory["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.contains(&exact.as_str()) && ids.contains(&repository.as_str()));
    let (_, searched, _) = env.call("memory_list", json!({"query": "note"})).await;
    assert_eq!(searched["count"], 2);
    let (error, _, text) = env
        .call("memory_list", json!({"include_global_user": true}))
        .await;
    assert!(error);
    assert_eq!(
        text,
        "memory_list accepts only query, type, statuses, tags, limit, and offset"
    );

    for id in [&exact, &repository] {
        let (error, shown, _) = env.call("memory_show", json!({"id": id})).await;
        assert!(!error);
        assert_eq!(shown["memory"]["id"], json!(id));
    }
    for id in [&project, &global] {
        let (error, _, text) = env.call("memory_show", json!({"id": id})).await;
        assert!(error);
        assert_eq!(text, "memory not found in scope");
    }
}

/// The model tool path applies review decisions like `qt memory review
/// decide --yes`: rejecting a Dream artifact rejects the Dream memory,
/// rejecting a compression proposal only closes the review.
#[tokio::test]
async fn review_apply_tool_mutates_like_the_cli() {
    let env = Env::new();
    let scope = env.runtime.scope();
    let a = env.remember(
        "Cache keys include the branch",
        MemoryStatus::Active,
        "user",
    );
    let b = env.remember("Cache is per branch", MemoryStatus::Active, "user");
    let dream =
        qt_memory::post_processing::PostProcessingService::new(Arc::clone(env.runtime.store()))
            .remember_dream_artifact(
                &scope,
                qt_memory::post_processing::DreamArtifactRequest {
                    cycle_id: "c1".into(),
                    content: "Branch switches may invalidate the cache".into(),
                    source_memory_ids: vec![a.clone(), b.clone()],
                    confidence: 0.4,
                    ..Default::default()
                },
            )
            .unwrap();
    let decide = |id: String| {
        let env = &env;
        async move {
            let (error, preview, text) = env
                .call(
                    "memory_review_preview",
                    json!({"id": id, "action": "reject"}),
                )
                .await;
            assert!(!error, "{text}");
            let (error, applied, text) = env
                .call(
                    "memory_review_apply",
                    json!({
                        "id": id, "action": "reject",
                        "expected_revision": preview["review_revision"],
                        "idempotency_key": preview["idempotency_token"],
                    }),
                )
                .await;
            assert!(!error, "{text}");
            (preview, applied)
        }
    };
    let (preview, applied) = decide(dream.review_id.clone()).await;
    assert_eq!(
        preview["will_do"][0],
        "reject the proposal and exclude its subject from current recall"
    );
    assert_eq!(applied["status"], "applied");
    assert_eq!(applied["domain_mutations_applied"], true);
    assert_eq!(
        env.runtime.store().get(&scope, &dream.id).unwrap().status,
        MemoryStatus::Rejected
    );

    let left = env.remember("use rg for search", MemoryStatus::Candidate, "agent");
    let right = env.remember("use rg to search", MemoryStatus::Candidate, "agent");
    let compression = env
        .runtime
        .store()
        .add_review(
            &scope,
            qt_memory::review::ReviewItemWrite {
                kind: "compression_candidate".into(),
                reason: "duplicates".into(),
                subject_id: left.clone(),
                candidate_json: json!({"source_ids": [left, right], "content": "use rg for search", "confidence": 0.9})
                    .to_string(),
                ..Default::default()
            },
        )
        .unwrap();
    let (preview, applied) = decide(compression).await;
    assert_eq!(
        preview["will_do"][0],
        "close the proposal as rejected without changing memory"
    );
    assert_eq!(applied["status"], "no_op");
    assert_eq!(
        env.runtime.store().get(&scope, &left).unwrap().status,
        MemoryStatus::Candidate
    );
}

#[test]
fn reviewed_actions_reject_same_status_drift_on_each_endpoint() {
    use qt_memory::manage::{UpdateRequest, supersede_reviewed, update, update_reviewed};
    let env = Env::new();
    let scope = env.runtime.scope();
    let a = env.remember("first", MemoryStatus::Candidate, "user");
    let b = env.remember("second", MemoryStatus::Candidate, "user");
    let first = env.runtime.memories().get(&scope, &a).unwrap();
    let second = env.runtime.memories().get(&scope, &b).unwrap();
    let edit = |id: &str, content: &str| UpdateRequest {
        id: id.into(),
        content: Some(content.into()),
        reason: "edit".into(),
        actor: "user".into(),
        ..Default::default()
    };
    update(&env.runtime, &edit(&a, "first changed")).unwrap();
    assert!(update_reviewed(&env.runtime, &edit(&a, "another"), &first).is_err());
    assert!(supersede_reviewed(&env.runtime, &first, &second, "merge", "user").is_err());
    let current = env.runtime.memories().get(&scope, &a).unwrap();
    update(&env.runtime, &edit(&b, "second changed")).unwrap();
    assert!(supersede_reviewed(&env.runtime, &current, &second, "merge", "user").is_err());
    assert_eq!(
        env.runtime.memories().get(&scope, &a).unwrap().status,
        MemoryStatus::Candidate
    );
    let replacement = env.runtime.memories().get(&scope, &b).unwrap();
    supersede_reviewed(&env.runtime, &current, &replacement, "merge", "user").unwrap();
    assert!(qt_memory::manage::reserved("  security:restricted"));
}
