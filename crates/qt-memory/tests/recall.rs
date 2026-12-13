mod common;

use std::sync::Arc;

use common::*;
use qt_memory::context::{CONTEXT_PREFIX, CONTEXT_SUFFIX};
use qt_memory::recall::{GraphRecallOptions, StructuredRecallOptions, hashed_similarity};
use qt_memory::retrieval::{AssertionEvidence, MemoryAssertion, MemoryEntity};
use qt_memory::review::ReviewItemWrite;
use qt_memory::*;

fn active(fixture: &Fixture, scope: &MemoryScope, content: &str) -> String {
    fixture.remember(scope, content, MemoryStatus::Active)
}

#[test]
fn lexical_recall_scores_with_bm25_relevance() {
    let fixture = Fixture::new();
    let scope = scope();
    let id = active(&fixture, &scope, "Use ripgrep for searching the repository");
    active(&fixture, &scope, "Unrelated note about coffee");
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "ripgrep searching".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(results.len(), 1, "FTS keeps only matching memories");
    let item = &results[0];
    assert_eq!(item.memory.id, id);
    let score = &item.score;
    // The only lexical match is the best one: relative BM25 relevance 1.
    assert_eq!(score.lexical, 1.0);
    assert_eq!(
        score.hashed_similarity,
        hashed_similarity("ripgrep searching", &item.memory.content),
        "still reported, no longer weighted"
    );
    assert_eq!(score.scope, 1.0);
    assert_eq!(score.lexical_rank, 1);
    let expected = 0.50 * 1.0 + 0.18 * 0.5 + 0.10 * 0.0 + 0.08 * score.freshness + 0.14 * 1.0;
    assert!((score.total - expected).abs() < 1e-12);
    assert!(item.eligible_for_context);
    assert!(item.warnings.is_empty(), "{:?}", item.warnings);

    recall.record_access(&scope, &results).unwrap();
    assert_eq!(fixture.store.get(&scope, &id).unwrap().access_count, 1);
}

#[test]
fn unicode_recall_and_tokenless_queries_do_not_browse_the_scope() {
    let fixture = Fixture::new();
    let scope = scope();
    active(&fixture, &scope, "東京 station");
    active(&fixture, &scope, "Use ripgrep");
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let context = ContextService::new(Arc::clone(&fixture.store));
    for (query, station, ripgrep) in [
        ("東京", true, false),
        ("東京 ripgrep", true, true),
        ("🚀", false, false),
        ("--_!", false, false),
        ("", true, true),
    ] {
        let matches = recall
            .recall(
                &scope,
                &RecallRequest {
                    query: query.into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let pack = context
            .build(&scope, &matches, &ContextOptions::default(), &[])
            .unwrap();
        assert_eq!(pack.markdown.contains("東京 station"), station, "{query:?}");
        assert_eq!(pack.markdown.contains("Use ripgrep"), ripgrep, "{query:?}");
    }
}

#[test]
fn relevance_ranks_ahead_of_scope_and_weak_matches_are_cut() {
    let fixture = Fixture::new();
    let exact = scope();
    let durable = durable_memory_scope(exact.clone());
    // A strong match stored at the broader (branch) scope and a weak one in
    // the caller's exact scope.
    let strong = active(
        &fixture,
        &durable,
        "Biscuit the beagle needs his deworming tablet every March",
    );
    let weak = active(
        &fixture,
        &exact,
        "March planning meeting notes for the release train and its many long agenda items",
    );
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let request = |ratio: f64| RecallRequest {
        query: "When in March does the beagle Biscuit get his deworming tablet?".into(),
        min_lexical_ratio: ratio,
        ..Default::default()
    };
    let all = recall.recall(&exact, &request(0.0)).unwrap();
    let ids: Vec<_> = all.iter().map(|item| item.memory.id.clone()).collect();
    assert_eq!(
        ids,
        [strong.clone(), weak.clone()],
        "relevance before scope"
    );
    assert!(all[0].score.scope < all[1].score.scope);
    // With the default cutoff the weak, scope-near match is dropped.
    let cut = recall
        .recall(
            &exact,
            &RecallRequest {
                query: request(0.0).query,
                ..Default::default()
            },
        )
        .unwrap();
    let ids: Vec<_> = cut.iter().map(|item| item.memory.id.clone()).collect();
    assert_eq!(ids, [strong]);
}

#[test]
fn stop_words_do_not_match_on_their_own() {
    let fixture = Fixture::new();
    let scope = scope();
    let id = active(&fixture, &scope, "The deploy uses blue-green rollouts");
    active(
        &fixture,
        &scope,
        "What is the plan for the offsite and where is it?",
    );
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "what is the deploy story?".into(),
                min_lexical_ratio: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
    let ids: Vec<_> = results.iter().map(|item| item.memory.id.clone()).collect();
    assert_eq!(
        ids,
        [id],
        "only the content word `deploy`/`story` is searched"
    );
    // A query made only of stop words still searches them.
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "what is it".into(),
                min_lexical_ratio: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!results.is_empty());
}

#[test]
fn recall_warnings_and_critical_conflicts() {
    let fixture = Fixture::new();
    let scope = scope();
    let hypothesis = fixture
        .store
        .add(
            &scope,
            MemoryWrite {
                content: "deploy with make release".into(),
                status: MemoryStatus::Hypothesis,
                confidence: 0.2,
                ..Default::default()
            },
        )
        .unwrap();
    let blocked = active(&fixture, &scope, "deploy using the staging script");
    fixture
        .store
        .add_review(
            &scope,
            ReviewItemWrite {
                kind: "conflict".into(),
                subject_id: blocked.clone(),
                candidate_json: serde_json::json!({
                    "memory_ids": [blocked], "severity": "critical", "summary": "conflict",
                })
                .to_string(),
                ..Default::default()
            },
        )
        .unwrap();
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "deploy".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let find = |id: &str| results.iter().find(|item| item.memory.id == id).unwrap();
    let tentative = find(&hypothesis);
    assert!(
        tentative
            .warnings
            .contains(&"hypothesis; verify before relying on it".to_string())
    );
    assert!(tentative.warnings.contains(&"low confidence".to_string()));
    assert!(
        tentative
            .warnings
            .contains(&"no durable source locator".to_string())
    );
    let conflicted = find(&blocked);
    assert!(!conflicted.eligible_for_context);
    assert!(
        conflicted
            .warnings
            .contains(&"critical unresolved conflict; excluded from guidance context".to_string())
    );
    assert!(!recall.eligible_for_context(&scope, &blocked, RecallPolicy::Balanced, false));
}

#[test]
fn graph_recall_follows_edges_and_fuses_ranks() {
    let fixture = Fixture::new();
    let scope = scope();
    let root = active(&fixture, &scope, "authentication module uses tokens");
    let linked = active(&fixture, &scope, "session expiry is fifteen minutes");
    fixture
        .store
        .add_edge(&scope, GraphEdge::new(&root, &linked, "related_to"))
        .unwrap();
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "authentication".into(),
                graph: GraphRecallOptions {
                    enabled: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(results.len(), 2);
    let neighbor = results
        .iter()
        .find(|item| item.memory.id == linked)
        .unwrap();
    assert_eq!(neighbor.graph_path_ids, vec![root.clone(), linked.clone()]);
    assert_eq!(neighbor.graph_path_relations, vec!["related_to"]);
    assert_eq!(neighbor.graph_path_reverse, vec![false]);
    assert_eq!(neighbor.score.graph_rank, 2);
    assert!((neighbor.score.reciprocal_rank_fusion - 1.0 / 62.0).abs() < 1e-12);
    let first = &results[0];
    assert_eq!(first.memory.id, root);
    assert!((first.score.total - (1.0 / 61.0 + 1.0 / 61.0)).abs() < 1e-12);

    let context = ContextService::new(Arc::clone(&fixture.store));
    let pack = context
        .build(&scope, &results, &ContextOptions::default(), &[])
        .unwrap();
    assert!(pack.markdown.starts_with(CONTEXT_PREFIX));
    assert!(pack.markdown.ends_with(CONTEXT_SUFFIX));
    assert!(
        pack.markdown
            .contains(&format!("[Graph bundle root {linked}]\n"))
    );
    assert!(
        pack.markdown
            .contains(&format!("[Graph relation {root} -related_to-> {linked}]\n"))
    );
    assert_eq!(pack.memory_ids, vec![root, linked]);
}

fn structured_fixture(fixture: &Fixture, scope: &MemoryScope) -> (String, String, String) {
    let memory = active(fixture, scope, "The billing service depends on postgres");
    let billing = fixture
        .store
        .add_entity(
            scope,
            MemoryEntity {
                kind: "service".into(),
                name: "billing".into(),
                aliases: vec!["billing-svc".into()],
                ..Default::default()
            },
        )
        .unwrap();
    let postgres = fixture
        .store
        .add_entity(
            scope,
            MemoryEntity {
                kind: "database".into(),
                name: "postgres".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let revision = fixture.store.retrieval_revision(scope, &memory).unwrap();
    fixture
        .store
        .add_assertion(
            scope,
            MemoryAssertion {
                memory_id: memory.clone(),
                revision,
                subject_id: billing.id.clone(),
                predicate: "depends_on".into(),
                object_id: postgres.id.clone(),
                evidence: vec![AssertionEvidence {
                    source_uri: "file:docs/arch.md".into(),
                    source_hash: "abc".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .unwrap();
    (memory, billing.id, postgres.id)
}

#[test]
fn structured_recall_resolves_aliases_and_renders_claims() {
    let fixture = Fixture::new();
    let scope = scope();
    let (memory, billing, postgres) = structured_fixture(&fixture, &scope);
    assert_eq!(
        fixture
            .store
            .find_entities(&scope, "billing-svc", RecallPolicy::Balanced, false, 10)
            .unwrap()[0]
            .id,
        billing
    );
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "anything unrelated".into(),
                structured: StructuredRecallOptions {
                    enabled: true,
                    subject: "billing-svc".into(),
                    ..Default::default()
                },
                graph: GraphRecallOptions {
                    enabled: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    let item = results
        .iter()
        .find(|item| item.memory.id == memory)
        .unwrap();
    assert_eq!(item.assertion_path.len(), 1);
    assert_eq!(item.assertion_path[0].from_entity_id, billing);
    assert_eq!(item.assertion_path[0].to_entity_id, postgres);
    let context = ContextService::new(Arc::clone(&fixture.store));
    let pack = context
        .build(&scope, &results, &ContextOptions::default(), &[])
        .unwrap();
    assert!(pack.markdown.contains(
        "[Assertion evidence path; individual stored claims, not a transitive inferred fact]\n"
    ));
    assert!(
        pack.markdown
            .contains("[Structured claim; stored assertion, not independently verified]\n")
    );
    assert!(
        pack.markdown
            .contains(&format!("[Traversal {billing} -depends_on-> {postgres}]"))
    );

    // A historical query returns the captured snapshot with a warning.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let before_update = now_ms();
    std::thread::sleep(std::time::Duration::from_millis(5));
    fixture
        .store
        .update(
            &scope,
            &memory,
            &MemoryPatch {
                content: Some("billing now uses mysql".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let historical = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "x".into(),
                structured: StructuredRecallOptions {
                    enabled: true,
                    subject: "billing".into(),
                    as_of: Some(before_update),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    let snapshot = historical
        .iter()
        .find(|item| item.memory.id == memory)
        .unwrap();
    assert!(snapshot.historical);
    assert_eq!(
        snapshot.memory.content,
        "The billing service depends on postgres"
    );
    assert!(snapshot.warnings.contains(
        &"historical assertion snapshot; current guidance requires revalidation".to_string()
    ));
}

#[test]
fn context_budget_and_omissions() {
    let fixture = Fixture::new();
    let scope = scope();
    for index in 0..20 {
        active(
            &fixture,
            &scope,
            &format!("budget memory number {index} {}", "x".repeat(200)),
        );
    }
    let recall = RecallService::new(Arc::clone(&fixture.store));
    let results = recall
        .recall(
            &scope,
            &RecallRequest {
                query: "budget memory".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let context = ContextService::new(Arc::clone(&fixture.store));
    let pack = context
        .build(
            &scope,
            &results,
            &ContextOptions {
                token_budget: 250,
                ..Default::default()
            },
            &[],
        )
        .unwrap();
    assert!(pack.markdown.len() <= 1000);
    assert!(pack.omitted > 0);
    assert!(pack.markdown.contains("\n## Relevant memories\n[Memory "));
    assert!(pack.markdown.contains("; status=active; confidence=0.5]\n"));
    assert_eq!(pack.estimated_tokens, pack.markdown.len().div_ceil(4));
    let tiny = context
        .build(
            &scope,
            &results,
            &ContextOptions {
                token_budget: 10,
                ..Default::default()
            },
            &[],
        )
        .unwrap();
    assert!(tiny.markdown.is_empty());
    assert_eq!(tiny.omitted, results.len());
    assert!(
        tiny.item_explanations
            .iter()
            .all(|item| item.reason == "context_envelope_exceeds_budget")
    );
    // A memory edited after recall is revalidated and omitted.
    fixture
        .store
        .update(
            &scope,
            &results[0].memory.id,
            &MemoryPatch {
                content: Some("changed".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let stale = context
        .build(&scope, &results[..1], &ContextOptions::default(), &[])
        .unwrap();
    assert!(stale.memory_ids.is_empty());
    assert_eq!(
        stale.item_explanations[0].reason,
        "memory_validation_failed"
    );

    context
        .update_block(&scope, "repo_rules", "Always run tests")
        .unwrap();
    let pinned = context
        .build(&scope, &[], &ContextOptions::default(), &[])
        .unwrap();
    assert!(
        pinned
            .markdown
            .contains("\n## Pinned blocks\n[Pinned block repo_rules]\nAlways run tests\n")
    );
    assert_eq!(pinned.block_ids, vec!["repo_rules"]);
}
