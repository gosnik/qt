# E2–E4 package and provider audit

Evidence is source inspection and the existing `target/p5-rc/rc-test.log`.
No builds or new runs were made for this audit. Paths below are relative to
`crates/qt-extensions/src/workbench/` unless qualified. A passing unit test
establishes the named check only. Ignored tests and SDK scripts are separate
qualification gates, not passes in the workspace log.

## E2

| Register ID | Implementation and evidence | Remaining evidence or limitation |
|---|---|---|
| ef1412cc38ad | `../script.rs` mailbox/pump_while and `compaction_hook_can_finish_before_start_returns_a_receiver` passed in log; test exercises callback ordering and startup failure. | Real repeated command and before/after hooks are not established by this test alone. |
| 0214add78da8 | `script.rs` restricts the Rhai engine; `cached_scripts_still_require_authority_and_cannot_access_ambient_apis`, `each_host_surface_requires_its_own_project_grant` passed. | Full installed-command attack matrix and recursive scheduling rejection need explicit CLI evidence. |
| 910844f90170 | `script_pool.rs` four-worker cap, `script_worker.rs` allocation limits; `invalid_reply_size_is_rejected_before_reading_a_body`, `full_input_pipe_cannot_hide_timeout_or_cancellation`, and CLI `installed_command_reuses_worker_and_preserves_state_after_denial` passed. | Log does not establish every loop/recursion/string/import case or four-slot saturation and recovery. |
| 1044a7ba9481 | `script_pool.rs`, `script_worker.rs`, `worker_heap.rs`, `script.rs::cache_key`; `compilation_reuse_stops_at_authority_and_source_boundaries`, `worker_heap::tests::budget_is_process_local_and_bounds_churn`, CLI worker reuse passed. | Linux limits are source-backed; idle expiry and all generation/module/grant invalidation combinations need dedicated evidence. |
| 96ed13be5438 | `component_worker.rs::command` uses /proc/self/exe on Linux. | Source inspected; live executable replacement with launch path removed not demonstrated in log. |
| 3fc8b62d9f14 | `mod.rs`, `inspection.rs`, `storage.rs`; `inspection_survives_disable_and_missing_package_without_reactivation`, `independent_project_grants_failed_upgrade_and_rollback`, `upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands` passed. | Full dependent-package exclusion and actionable UI diagnostic require separate evidence. |
| 9897f8ef759c | `script_pool.rs`, `script_worker.rs`, `component_worker.rs` supervision; `stalled_worker_is_reaped_on_timeout_or_cancellation`, `worker_caps_are_local_and_respect_inherited_limits`, full-pipe timeout test passed. | Desktop/CLI discovery, activation and migration timeout recovery not all proven by these unit checks. |
| 23a29c762640 | `workflow.rs`, `workflow/`, `storage.rs`, `examples/workbenches/revision/`, `sdk/revision-workflow.md`; `revision_workflow_readback_is_project_bound_and_revocable` passed. | Fresh-process full review/cancel, stale and retention bounds need CLI transcript evidence. |
| 6f37d21be4d4 | `archive.rs::verify_references`, `checks_declared_text_assets_before_installation` passed. | Real CLI template execution and all malformed UTF-8/size/traversal cases not independently shown in workspace log. |
| 2ff8aef8b0bb | `script.rs` verified module resolver, `mod.rs`; `verified_modules_are_self_contained_and_bounded`, `verified_imports_reject_traversal_and_cycles_without_activation` passed. | Installed example import and rollback under forbidden import need full CLI trace. |
| 68f160789be2 | `manifest.rs::parse`, `solve_dependencies`; strict manifest, solver stable digest, late constraint backtracking and missing/cycles tests passed. Legacy discovery lives in `../loader.rs`; `loader::tests::discovery_dedups_and_loads_packages` passed. | No further failure observed for named unit cases; full legacy discovery equivalence remains broader than that test. |
| 040a4e8bdf64 | `archive.rs::install/open`, `verify_archive`, `archive_contents`; digest, detached signature, nonportable targets and concurrent publisher tests passed. | Archive expansion and corruption/reopen cases require dedicated evidence beyond named checks. |
| ecb3b26e84b1 | `script.rs`, `mod.rs`; `layouts_accept_only_their_own_qualified_surfaces`, `each_host_surface_requires_its_own_project_grant`, `mixed_docks_are_project_local_and_independently_revocable` passed. | Real two-view desktop exercise and invalid registration rollback need UI or integration evidence. |
| d1a198b7ccc4 | `manifest.rs`, `archive.rs`, `mod.rs`; manifest references, dependency solver and independent project grants/failed upgrade tests passed. | Full size/target rejection matrix and install versus enable versus activation UI still require separate evidence. |
| 9fc545b05525 | `script.rs` limits, verified resolver and compilation cache; `script_pool.rs`, `worker_heap.rs`, `storage.rs`; cached authority, module bounds and worker heap tests passed. | Not a blanket proof of event cascades, callbacks or every host capability under installed packages. |
| 02c97a9d2ff6 | `storage.rs::upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands`, `mod.rs::independent_project_grants_failed_upgrade_and_rollback`, `layouts::tests::package_tabs_restore_only_with_the_declared_provider` passed. Development and Novelist examples exist. | Complete live desktop reload, callback draining and shared graph/layout composition still require explicit evidence. |

## E3–E4

| Register ID | Implementation and evidence | Remaining evidence or limitation |
|---|---|---|
| a16bb464c726 | `native.rs`, `sdk/native/conformance_provider.c`, `examples/providers/kinematics/`; incompatible/incomplete table tests passed. `sdk/check-providers.sh` exercises trust and incompatible ABI. | Script is not run by workspace log; independent native provider execution requires its SDK evidence. |
| 8f3f89d86695 | `wasm.rs`, `crates/qt-kinematics-wasm/`, `sdk/check-providers.sh`; `sdk/check-wasm-limits.sh` covers fault components. | No executed Wasm kinematics comparison in workspace log; SDK gate required. |
| 2f4a1c61bc74 | `native_abi.rs`, `native.rs::NativeProvider`, `sdk/native/`; `c_layout_has_expected_header_prefix` and `rejects_incompatible_or_incomplete_tables` passed. | C conformance test ignored in workspace run; process lifetime, cancellation and independent ABI probe require SDK check. Native code is trusted in-process. |
| 725cbac68a42 | `sdk/wit/workspace-provider.wit`, `wasm.rs::component_config/component_store`, `component_worker.rs`; worker caps and timeout recovery tests passed. | Guest fault/cancellation test ignored in workspace run; actual component execution requires SDK gate. |
| f2866c43719f | `providers.rs`, `sdk/check-providers.sh` compares native and Wasm x/y with 1e-12 tolerance and checks trust, revoke and no implicit selection. | Script results not present in workspace log; do not infer numerical parity from ABI unit tests. |
| 35997bce88cf | `sdk/native/qt_native_provider_v1.json`, `generate_abi.py`, generated header and `native_abi.rs`; documented `--check` in `sdk/native/README.md` and SDK script. | Workspace log does not run generator drift check. |
| 460fb262f551 | `native.rs::c_abi_conformance_fixture`, `sdk/native/abi_layout.c`, `conformance_provider.c`; independent C fixture explicitly ignored in workspace log. | Run `sdk/check-providers.sh` / ignored C test for offsets, callbacks, duplicate reply, cancellation and destroy evidence. |
| 20907b7da6cd | `component_worker.rs` disposable process, parent deadline and limits; `stalled_worker_is_reaped_on_timeout_or_cancellation` and `worker_caps_are_local_and_respect_inherited_limits` passed. | Real cold compilation timeout followed by healthy invocation and no native fallback is in `sdk/check-wasm-limits.sh`, not executed in log. |
| dc0e03db4494 | `wasm.rs::component_store`, `crates/qt-kinematics-wasm/` fault features, `sdk/check-wasm-limits.sh` memory and host-budget cases. | No guest memory-growth or host-budget CLI run in workspace log. |
| e01b368a40f3 | `wasm.rs::tests::cancellation_interrupts_executing_guest_without_poisoning_other_stores` and `sdk/check-wasm-limits.sh` denied-import and in-flight cancellation fixtures. | Cancellation test explicitly ignored in workspace log; SDK gate required for concurrent isolation and subsequent success. |

The older commit `8f534d8` records the compaction mailbox fix and
`92565d8` the legacy Rhai runtime. These are historical implementation
references, not substitutes for the current integration gates. The SDK
instructions are in [workbench-sdk.md](workbench-sdk.md),
[sdk/native/README.md](../sdk/native/README.md) and
[revision-workflow.md](../sdk/revision-workflow.md).
