# Milestone 2 harness and sessions audit

IDs below follow the fifteen checklist rows in PLAN.md, in order. Evidence is from the current source and target/redesign/bx-workspace-test.log. The log records a workspace run, including the 14 qt-core harness integration tests. It does not independently prove every historical GUI interaction.

| ID | Implementation and evidence | Assessment |
| --- | --- | --- |
| M2.01 | qt-core/src/session.rs: SessionEntry::from_value, migrate_to_current, context_from_path; harness/stats.rs::compute_stats. session::tests::migrates_v1_and_v2_files, compaction_replay_keeps_entries_from_first_kept; harness::stats::tests::counts_and_per_model_usage passed. | Typed required fields are checked, but open_with deliberately retains malformed entries as Unknown and records diagnostics. Not strict rejection of the entire file. Clarify what strict validation promises. |
| M2.02 | session.rs: branch, branch_with_summary, tree, context_at; engine.rs tree navigation; qt-app/src/sessions.rs. tree_branching_labels_and_summaries and tree_navigation_fork_clone_and_labels passed. | Core and navigation integration covered; GUI historical verification not rerun here. |
| M2.03 | session.rs: create_branched_session, clone_to, missing_cwd_issue; engine.rs fork and switch; qt-cli/src/session.rs confirm_missing_cwd. sessions_fork_clone_switch_export_compact_and_bash and session_catalog_resolution_import_and_fork passed. | Core flow covered. Missing-cwd prompt is a UI interaction and was not independently exercised in this audit. |
| M2.04 | session.rs: resolve_id_prefix, resolve_session_dir, list_sessions; qt-cli/src/session.rs flags and qt-app/src/sessions.rs. catalog_resolves_prefixes_and_recent_sessions passed. | Catalog and import/fork covered by tests. GUI picker and environment precedence have separate coverage requirements. |
| M2.05 | harness/compaction.rs: cut point and iterative summaries; engine.rs compact; session.rs context_from_path. cut_point_never_splits_tool_results_and_detects_split_turns, iterative_compaction_uses_previous_summary_and_details, manual_and_threshold_compaction_update_iteratively passed. | Covered by focused tests. |
| M2.06 | engine.rs compaction callbacks and agent.rs request loop. context_overflow_compacts_and_retries_once passed. | Threshold and overflow exercised; PLAN's “unwired” annotation is stale. |
| M2.07 | engine.rs continuation and compaction logic; qt-core/tests/harness.rs::compaction_before_tool_continuation_keeps_results_and_retries_required_reasoning passed. | Covered. |
| M2.08 | harness/overflow.rs::is_context_overflow; detects_provider_overflow_errors and detects_silent_and_length_overflow passed. | Covered. |
| M2.09 | provider/http.rs retry policy, Retry-After parsing; transient_errors_are_retried_with_backoff, retries_give_up_after_max_attempts, retries_honour_retry_after_and_its_limit passed. | Covered; “unwired” annotation is stale. |
| M2.10 | agent.rs reasoning-only continuation; reasoning_only_length_stop_continues_instead_of_dead_ending and reasoning_only_length_gives_up_with_a_warning passed. | Continuation and warning covered. Expanded thinking UI state requires desktop evidence. |
| M2.11 | harness/queue.rs delivery modes, engine.rs queue settings; modes_control_delivery and steering_and_follow_up_queues_deliver_in_order passed. | Core covered. Enter-while-running is a frontend behavior. |
| M2.12 | agent.rs parallel_safe dispatch; parallel_safe_batches_run_concurrently_in_source_order and tools::registry::tests::read_only_tools_are_parallel_safe passed. | Wired and covered; “unwired” annotation is stale. |
| M2.13 | harness/hooks.rs chain dispatch; agent.rs context, provider, tool hooks; engine.rs agent start and before-compact, session before-switch/fork/tree. chains_and_blocks_in_registration_order, lifecycle_hooks_chain_and_replace, auto_retry_and_extension_hook_errors_are_streamed passed. | Hook primitives and several integrations covered. Hook registration tests alone do not establish every lifecycle event reaches external extensions. |
| M2.14 | engine.rs deferred changes and save points, tools-config persistence; runtime_changes_during_a_turn_apply_at_the_next_save_point and metadata_tools_and_goals_persist passed. | Covered. |
| M2.15 | harness/goals.rs accounting and commands; engine.rs goal_command and goal_continuation; goals_continue_until_the_model_completes_them and goal_time_spent_before_completion_is_kept passed. | Covered. |

## Reference and remaining checks

Pi contracts are in reference/pi/packages/coding-agent/src/core/session-manager.ts and compaction/, and reference/pi/packages/agent/src/agent-loop.ts. The latter supports parallel execution with sequential tools forcing a sequential batch, consistent with the native safety gate.

A concrete validation distinction is reproducible by opening a JSONL session with a valid header and an entry such as `{"type":"model_change","id":"a","parentId":null}`. SessionEntry::from_value rejects the missing provider, while Session::open_with retains the raw entry as Unknown and exposes the error through diagnostics. QT enforces strict entry validation with recovery. An invalid typed entry cannot change the selected model. Keeping its ID allows the next valid child to remain on the active branch. Pi’s loadEntriesFromFile also skips malformed lines and checks the header. Rejecting an entire damaged file would lose readable work.

This audit did not run an isolated desktop. Keep UI claims limited to the recorded verification. No source changes were made.
