# Foundation and wave 1 integration audit

Scope is the register rows corresponding to PLAN.md lines 1429–1453. Evidence is source inspection and the existing target/redesign/bx-workspace-test.log, not a new desktop run. Test names below are searchable in that log. States remain for the register owner to decide.

| Register ID | Evidence | Remaining qualification |
|---|---|---|
| e92a58b0aa09 | crates/qt-core, qt-app, qt-cli manifests and workspace; qt-app uses Bevy/egui. | Original GPUI wording is obsolete after framework migration. |
| 0d8fa1470dc7 | qt-core/src/config.rs AgentHome and atomic writer; auth/mod.rs save; settings_and_auth_round_trip_preserving_unknown_keys; Unix auth tests check 0600. | No new archived-home migration run. |
| 1b93697d43e5 | provider/anthropic.rs stream/build_request; provider/openai.rs chat stream; ollama.rs generic_openai_compatible_discovery; streams_from_server_with_retry and expired_oauth_token_is_refreshed_persisted_and_sent. | Live external provider credentials not tested. |
| 6c0962ab959b | provider/models.rs lists_catalog_and_discovered_models; catalog/openrouter.rs discovery_falls_back_to_cache_and_credits; provider/codex_models.rs discovers_refreshes_and_scopes_codex_models. | Live services not tested. |
| 768259720719 | qt-core/src/tools/{registry,read,edit,write,grep,find,ls,bash}.rs; offsets_and_limits, tool_writes_and_reports_diff, unknown_tool_and_bad_args_are_errors. | No exhaustive Pi schema comparison in this audit. |
| 48ed2f44802a | agent.rs, agent/preview.rs, provider/mod.rs sanitize_history; sanitize_drops_orphans, stalled_receiver_keeps_hooks_final_message_and_cancel_receipts_in_order. | No fresh end-to-end cancellation run. |
| 78ee22232bcc | resources/mod.rs load_resources, prompt.rs, engine.rs reload_resources; project_instructions_and_files_reach_the_system_prompt, discovery_order_and_snapshot. | — |
| ed479fecce30 | session.rs and engine.rs; migrates_v1_and_v2_files, compaction_replay_keeps_entries_from_first_kept, transcript_pages_follow_active_ancestry_across_compaction. | No independent external Pi replay in this audit. |
| b044ba9f7de2 | qt-app/src/chat.rs, chat/transcript.rs, chat/preferences/picker.rs, layouts.rs, desktop.rs theme; local_line_links_are_project_relative, routes_keep_namespaces_and_ambiguous_local_names. | Visual and keyboard behavior require isolated desktop evidence. |
| 4178eda93d0d | qt-app/src/chat/transcript/compaction.rs; only_older_rows_and_explicit_allowlist. PLAN records bu/bx live boundary checks. | Automated unit coverage does not independently establish live visual boundary. |
| e1baaa1051cf | qt-app/src/chat/transcript.rs thinking rendering and state; PLAN records sdk/check-transcript-rows.py and sdk/check-thinking-live.py. | Existing live evidence is historical; no fresh desktop run. |
| 98980bd8d1e4 | qt-cli/src/main.rs and print execution; print_mode_runs_extension_commands_input_hooks_and_templates, json_mode_prints_pi_event_lines_and_exit_codes. | — |
| 6ac3fc8d606f | qt-runtime/src/runtime.rs builder, qt-core/src/engine.rs tool context and tools/mod.rs; reads_policy_from_settings, settings_layering_and_project_narrowing, public_policy_blocks_local_targets_and_offline_mode. | — |
| 05e603e72853 | engine.rs reload_resources calls resources::load_resources; runtime.rs resource_options; project_files_win_over_agent_home, cli_append_without_discovered_file. | — |
| 60dd40ff38aa | qt-runtime/src/runtime.rs build registers index_tools, memory_tools, MCP tool source, llama backend and extension hooks; qt-cli and qt-app use runtime. discovers_paginated_tools_and_logs_stderr, discovery_reads_real_gguf_headers, loader::tests::discovery_dedups_and_loads_packages. | Library tests alone do not prove every service in a single live app/CLI run. |
| 0e9acc3cb635 | qt-core/src/provider/backend.rs and provider/mod.rs stream dispatch via backend; qt-runtime/src/runtime.rs provider_backend(llama.clone()); qt-llama provider::tests::errors_and_cancellation. | No live local inference in this audit. |
| b54afadf86f2 | qt-core/src/migrations.rs provider ID migration; provider_id_migration_defaults_to_local and provider_id_migration_prefers_ollama_instances. | — |

The workspace log is a recorded run. It does not establish current desktop appearance or external service behavior. Historical GPUI references in Foundation are superseded by the Bevy desktop.
