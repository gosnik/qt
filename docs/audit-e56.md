# E5–E6 register audit

Coverage is in PLAN.md register order. R numbers identify individual acceptance bullets, including the three unbulleted acceptance headings E5.3–5. Repeated IDs are distinct bullets. Historical claims below are from PLAN.md and its linked workspace-engine-e0 measurements; they are not new runs. Source references locate implementation or relevant harnesses. The current local evidence is the existing log, not proof that every historical UI or platform gate was rerun.

`target/p5-rc/rc-test.log` records 1,443 passed, 0 failed, 26 ignored (sum of test-result lines). In particular it records current projection, editor, layout and activity tests. Ignored timing/browser/font-dependent tests are not established by that run. `target/p5-final/ignored-summary` and `target/p5-final/ignored/*.log` are a previous snapshot. Seven logged targets passed their selected ignored tests (12 in qt-app and one each in six other targets). These are historical auxiliary executions, not a rerun on the RC snapshot. No builds or UI runs were performed for this audit.

Paths beginning with qt-* below are relative to crates/. Test and harness names indicate relevant evidence, not necessarily a complete test of each acceptance criterion.

| Register | ID / topic | Source or test reference | Evidence and remaining limits |
|---|---|---|---|
| R01 | Coordinator restart handoff | `crates/qt-subagents/src` · workers lock/restart | Historical Linux duplicate-descriptor fix; lock-holder identity originally missing. |
| R02 | E5.3 storage grants | `crates/qt-extensions/src/workbench/storage.rs` · upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands | Historical scoped storage fixture; current source retains revision checks. |
| R03 | E5.3 schema migration | `crates/qt-extensions/src/workbench/storage.rs` · upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands | Historical migration/rollback and corrupt snapshot checks. |
| R04 | E5.3 storage verification | `crates/qt-extensions/src/workbench/storage.rs` · upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands | Historical two-project CLI checks; stale writes and revoked grants. |
| R05 | E5.4 portable SDK | `crates/qt-extensions/tests/workbench_compatibility.rs` · script_only_v1_project_survives_reload_and_rejects_future_sdk | Portable fixture; remote platform CI not established by local run. |
| R06 | E5.4 provider comparison | `sdk/measure-providers.py` · E5.4 provider harness | Linux fresh-process measurements only; see E5.18/20 for later scope. |
| R07 | E5.4 SDK platform scope | `crates/qt-extensions/tests/workbench_compatibility.rs` · script_only_v1_project_survives_reload_and_rejects_future_sdk | Local portable test only; native and Wasm conformance scoped to Linux. |
| R08 | E5.5 review | `crates/qt-extensions/src/workbench/inspection.rs` · review/inspection | Historical human acknowledgment gate; cannot prove human attention. |
| R09 | E5.5 review verification | `crates/qt-extensions/src/workbench/inspection.rs` · review verification | Historical Linux cross-project and stale acknowledgment denials. |
| R10 | S7 / E5.33 · Dense minimap rendering | `crates/qt-app/src/viewport` · minimap mesh | Historical 1,000-project comparison; physical display unverified. |
| R11 | S7 / E5.32 · Display cadence and camera registration | `sdk/measure-portfolio.py` · private display probe | Historical Xvfb 60/120 only; physical presentation and high refresh remain open. |
| R12 | E5.29 · Large Portfolio navigation | `crates/qt-app/src/desktop/atlas` · atlas storage and navigation | Historical 1,000-project test; extreme dispersion can exceed fit. |
| R13 | E5.28 · Reactive worker delivery | `crates/qt-app/src/desktop/activity.rs` · worker wake delivery | Historical idle and streaming probe; polling remains for external changes. |
| R14 | E5.27 · Portfolio card picking | `crates/qt-app/src/viewport/world.rs` · frontmost_world_plate_masks_lower_actions_but_rounded_corners_do_not | Current projection test in rc log; physical cadence separate. |
| R15 | E5.26 · World interaction | `crates/qt-app/src/viewport/world.rs` · unproject_uses_logical_pointer_units_at_fractional_and_capped_sizes | Current projection test in rc log; historical isolated zoom checks. |
| R16 | E5.25 world rendering | `crates/qt-app/src/viewport/world.rs` · fractional_world_projection_and_positions_stay_in_logical_units | Current projection test in rc log; physical mixed DPI open. |
| R17 | E5.25 picking and transitions | `crates/qt-app/src/viewport` · hidden_world_target_releases_camera_mesh_and_image | Current hidden-target test in rc log. |
| R18 | E5.24 · Focus after Activity navigation | `crates/qt-app/src/desktop/activity.rs` · keyboard_preview_follows_project_identity_and_restores_the_invoker | Historical Orca/AT-SPI speech check Linux only. |
| R19 | E5.23 · Activity shortcut preferences | `crates/qt-app/src/desktop/activity.rs` · shortcuts | Historical per-project shortcut persistence; platform spoken output unverified. |
| R20 | E5.22 · Keyboard and accessible Activity previews | `crates/qt-app/src/desktop/activity.rs` · burst_preserves_steps_dismissals_and_unrelated_chords | Current burst test in rc log; historical Linux assistive check. |
| R21 | E5.21 · Cached activity peek | `sdk/measure-editor.py` · E5.21 preview timing | Historical 38.5 ms quiet and 187.4 ms concurrent build p95; load target open. |
| R22 | E5.20 · Provider memory | `sdk/measure-providers.py` · --rss | Historical Linux individual high-water mark, not summed process memory. |
| R23 | E5.19 · Layout write recovery | `crates/qt-app/src/desktop/atlas/storage.rs` · failed_flush_requeues_the_latest_map_snapshot | Current atlas failure test in rc log; layout persistence also in layouts.rs. |
| R24 | E5.18 script timings | `crates/qt-extensions/src/workbench/timings.rs` · script/provider timings | Historical 31 samples per case; no cross-platform inference. |
| R25 | E5.18 provider timings | `crates/qt-extensions/src/workbench/wasm.rs` · provider timings | Historical cold/warm comparisons; production isolation retained. |
| R26 | E5.17 · Wire geometry | `crates/qt-app/src/viewport.rs` · diagonal_wire_preserves_endpoints_and_physical_width | Current geometry test in rc log. |
| R27 | E5.16 · Dense graph rendering | `crates/qt-app/src/graph/paint.rs` · dense graph rendering | Historical 80-node comparison; measured rates below requested cadence. |
| R28 | E5.15 · Graph layout and workspace persistence | `crates/qt-app/src/graph` · graph layout and persistence | Historical 22–23 updates versus 349; storage failure recovery separate. |
| R29 | E5.14 · Native package installation and worker smoke check | `crates/qt-extensions/src/packages.rs` · qt-cli/tests/workbench_worker.rs | Historical native installation smoke on three OSes; local log does not prove native runs. |
| R30 | E5.13 · macOS script worker limits | `crates/qt-extensions/src/workbench/worker_heap.rs` · allocation accounting | Historical native macOS Rust allocation test; native mappings/stacks excluded. |
| R31 | E5.12 · Windows worker containment | `crates/qt-extensions/src/workbench/windows_job.rs` · Windows job membership | Historical native Windows x64 limits; local log cannot establish Windows execution. |
| R32 | E5.11 · Graph frame cadence | `crates/qt-app/src/graph/paint.rs` · graph frame cadence | Historical 61 Hz pan / 56.4 Hz zoom; zoom p95 open. |
| R33 | E5.11 · Graph frame cadence | `crates/qt-app/src/graph/arrange.rs` · saved_centers_are_immutable_and_new_cards_clear_them | Historical gesture drift and cadence; zoom p95 remains open. |
| R34 | E5.10 caret | `crates/qt-app/src/layouts.rs` · blink_caret | Historical caret preference; physical power remains open. |
| R35 | E5.10 presentation | `crates/qt-app/src/files/viewport` · focused editor redraws | Historical CPU and latency measurement; 25 ms target open. |
| R36 | E5.9 · Concurrent workloads | `crates/qt-app/src/phase_trace.rs` · E5.9 concurrent workloads | Historical indexing and CPU inference; typing p95 48.1/52.5 ms. |
| R37 | E5.8 · Cached project navigation | `crates/qt-app/src/desktop/trail.rs` · E5.8 cached navigation | Historical held/quick shortcut p95 49.1/105.8 ms; load target open. |
| R38 | E5.7 startup | `crates/qt-app/src/startup.rs` · E5.7 startup | Historical Linux virtual display, no energy counters. |
| R39 | E5.6 streaming | `crates/qt-app/src/files/viewport` · E5.6 streaming latency | Historical Linux 48.1/48.7/47.7 ms typing p95; 25 ms open. |
| R40 | E5.1 package inspection | `crates/qt-extensions/src/workbench/inspection.rs` · package inspection | Historical two-window inspection, no current desktop rerun. |
| R41 | E5.2 scene indexes | `crates/qt-app/src/views/spatial.rs` · viewport_matches_scan_after_moves_reordering_and_replacement | Current scan equivalence test in rc log. |
| R42 | E5.2 viewport benchmark | `crates/qt-app/src/views/spatial.rs` · scene_viewport_benchmark | Ignored timing harness; current rc log marks ignored, not a fresh measurement. |
| R43 | Lease release during process creation | `crates/qt-extensions/src/workbench/mod.rs` · lease release during process creation | Historical duplicate-descriptor regression; local suite only establishes current test outcomes. |
| R44 | E5 provider leases | `crates/qt-extensions/src/workbench/journal.rs` · recovery_requires_exclusive_lease_and_protects_quarantine_from_rotation | Current source test; journal covers interrupted runs. |
| R45 | E5 provider journal | `crates/qt-extensions/src/workbench/journal.rs` · recovery_requires_exclusive_lease_and_protects_quarantine_from_rotation | Current source test; invocation lease and quarantine. |
| R46 | E5 persistence | `crates/qt-extensions/src/workbench/storage.rs` · upgrade_and_rollback_publish_matching_snapshots_and_reject_old_commands | Current source test; full E5 scope spans multiple stores. |
| R47 | E5 rollback | `crates/qt-app/src/extensions` · rollback review | Historical review/CI claim; no fresh remote CI evidence. |
| R48 | E5 manager / SDK | `crates/qt-app/src/extensions` · manager and SDK tooling | Historical platform matrix configured; native/Wasm conformance scoped to Linux x86-64. |
| R49 | E5.82 · Script worker allocation enforcement | `crates/qt-extensions/src/workbench/script_worker.rs` · script_worker_refuses_oversized_allocation_before_reading_guest_input | E5.82 native first-read allocation passed. Separate OS mapping checks appear under R50. |
| R50 | Platform containment | `crates/qt-extensions/src/workbench/windows_job.rs` · qt-extensions/src/workbench/worker_heap.rs | The isolated Mac kernel probe denied a large mapping. Rust now limits address-space growth as well as cumulative Rust allocations. The five named checks passed under arm64 macOS 26.6.2, including a normal Rhai call and a compiled component. Windows x64 passed all three native worker checks on dell, including job membership, resource limits and successful dispatch after an oversized request. Worker hashes matched. |
| R51 | Performance gates | `docs/workspace-engine-e0.md` · PERF-01/02 | Open: typing <25 ms, cached peek/switch <100 ms and physical 60 Hz not universally met. |
| R52 | E5.60 · Packaged component workers on desktop CI | `crates/qt-extensions/src/workbench/component_worker.rs` · qt-cli/tests/workbench_worker.rs | Installed-component test ignored by default; separately exercised with fixtures in prior evidence. |
| R53 | E5.59 · Lossless Activity shortcuts | `crates/qt-app/src/desktop/activity.rs` · burst_preserves_steps_dismissals_and_unrelated_chords | Current burst test in rc log; Linux interactive verification historical. |
| R54 | E5.58 · Preview latency breakdown | `crates/qt-app/src/phase_trace.rs` · E5.58 preview latency | Historical combined 120 Hz >100 ms; no universal target pass. |
| R55 | E5.57 · Cached cross-project Activity preview | `sdk/measure-editor.py` · E5.57 cached preview | Historical seven Linux runs; combined 120 Hz missed target. |
| R56 | E5.34 · Release-build input under combined load | `sdk/measure-editor.py` · E5.34 release workload | Historical 176 edits/switches each; typing p95 above goal. |
| R57 | E5.35 · Stream-only control | `sdk/measure-editor.py` · E5.35 stream-only control | Historical stream-only p95 above goal. |
| R58 | E5.36 · Prioritize editor input during streaming | `crates/qt-app/src/wake.rs` · conversation wakeups during typing | Historical paired 60 Hz; stream ordering and normal wake restoration. |
| R59 | E5.37 · Quick Save during editing | `crates/qt-app/src/files/autosave.rs` · quick save transition | Historical real disk transition; native macOS/non-US keys open. |
| R60 | E5.38 · Reproducible inference verification | `crates/qt-llama/tests` · deterministic discovery fixture | Historical randomized ancestor failure; local suite is a snapshot only. |
| R61 | E5.39 · Diagnose combined typing latency | `crates/qt-app/src/phase_trace.rs` · E5.39 stage timings | Historical 176 edits; serial did not resolve 25 ms goal. |
| R62 | E5.40 · Presentation latency controls | `docs/workspace-engine-e0.md` · E5.40 presentation requests | Historical Xvfb controls; default FIFO retained, physical presentation open. |
| R63 | S7 / E5.41 · Docked simulation cadence | `sdk/measure-kinematics.py` · E5.41 docked cadence | Historical virtual 120 Hz yielded ~58 changes/s; physical high refresh open. |
| R64 | S7 / E5.42 · Low-rate simulation pacing | `sdk/measure-kinematics.py` · E5.42 low-rate pacing | Historical 15 Hz p95 ~71 ms; hardware unverified. |
| R65 | E5.43 · Primary window sampling | `crates/qt-app/src/viewport` · E5.43 primary sampling | Historical Linux release comparison; no hardware presentation claim. |
| R66 | E5.44 · In-process editing load | `sdk/measure-editor.py` · E5.44 in-process load | Historical index and CPU inference overlap; physical performance target open. |
| R67 | E5.45 / E6 · Navigate long drafts | `crates/qt-app/src/files/find.rs` · repeated_enter_navigates_unicode_drafts_and_stale_results_do_not_jump | Current Unicode/stale test in rc log; full editor virtualization separate. |
| R68 | E5.46 / E6 · Rust source navigation | `crates/qt-app/src/files/rust_nav.rs` · sdk/check-code-navigation.py | Historical rust-analyzer desktop gate; unavailable server fallback. |
| R69 | E5.47 / E6 · Offline source highlighting | `crates/qt-app/src/files/syntax.rs` · tab_return_during_parse_and_stale_completion_preserve_live_styles | Current stale completion test in rc log; desktop palette checks historical. |
| R70 | E5.48 / E6 · Virtualized editor evaluation | `crates/qt-app/src/files/viewport/tests.rs` · large_windows_bound_line_count_width_and_source_bytes | Open: parity of full virtualized editor, IME/accessibility and timing requires qualification. |
| R71 | E6 | `docs/workspace-engine-e0.md` · E6 priorities | Planning decision only; remote collaboration, marketplace and advanced 3D/CAD deferred. |

## Stable register crosswalk

The local R numbers above include separate evidence rows for storage, platform scope and review. E5.48a–d share the viewport harness. See [editor measurements](workspace-engine-e0.md#e548d-paragraph-edits) for the four experiments and their historical scope.

| ID | Evidence rows | Requirement |
|---|---|---|
| 418cc65cb67b | R01 | Coordinator restart handoff |
| 7ffcfeae5ddd | R02 | Allow declared Rhai commands to read and propose versioned changes to plugin |
| e13aef58d954 | R03, R04 | Stage pure schema upgrades alongside registration. Publish only after valida |
| 9f5334a9f0be | R05 | Freeze a portable pre-storage SDK 1.0 package fixture and check its manifest |
| 82e5687fb481 | R06, R07 | Compare native and Wasm paths using the same installed package, validated co |
| 2b615dcdb61a | R08, R09 | Show verified entry and imported sources, current and proposed grants, publi |
| 781627184a17 | R10 | Compare the same 1,000-project camera workload with dense minimap markers ba |
| d5f769e25e7e | R11 | Reproduce the Portfolio pan on private 60 and 120 Hz Xvfb displays with an i |
| e09145204cba | R12 | Place new projects in batches without relocating saved or manually arranged  |
| b4fa8e2eb31b | R13 | Wake the Winit event loop on file, project, workspace package, activity feed |
| bcab04501b78 | R14 | Route project and nested card selection, activation and drag origin through  |
| d16fa3c9af46 | R15 | Resolve semantic zoom against the frontmost project through the Bevy orthogr |
| 202a0d4a1a7b | R16 | Use a Bevy orthographic camera and batched world geometry for the Portfolio  |
| 6f8cb3d3112b | R17 | Verify world-space picking and transition ownership separately (E5.26–27). C |
| e06ac6dc9ecf | R18 | After Jump or Review, check the actual project and session before moving key |
| dc69bd8deee4 | R19 | Let users choose an unassigned function key or disable Activity cycling per  |
| bc991e21e898 | R20 | Open and cycle cached activities with F4 and Shift+F4 without changing proje |
| 9b3a53347a70 | R21 | Measure the time from pressing the activity link to visible project details. |
| fe4ebd46e7f9 | R22 | Add opt-in Linux peak resident memory sampling to the fresh-process provider |
| 23c72e7354f8 | R23 | Suppress duplicate layout writes only after atomic publication succeeds. Ret |
| 306017e5487b | R24 | Measure registration with zero or one imported module on verified cold and w |
| cae331c4afa8 | R25 | Measure native and Wasm cold setup, fresh instances, warm calls, transfer si |
| 3b779b12ac2b | R26 | Keep stroke thickness stable at different zoom and device scales. Avoid conv |
| c52ea06f0abb | R27 | Batch the Bevy grid and wires into one mesh per visible target. Keep egui ca |
| 8301f809e3cd | R28 | Reuse graph topology and world-space placement while panning and zooming. Re |
| dc791df1724a | R29 | Exercise the actual CLI from package creation through activation, cached scr |
| e07c1aaec8b9 | R30 | Apply a CPU ceiling, disable core dumps and bound file growth before reading |
| e96ce1b7c02c | R31 | Before reading guest bytes, join an anonymous single-process Windows job wit |
| 6dab0108c9d4 | R32 | Measure rendered content changes during continuous pan and wheel zoom on the |
| b117ca4acb08 | R33 | Fix six-pixel pan drift on a closed pointer trajectory. Include the drag thr |
| c052e4c7350d | R34 | Default to a steady text caret. Offer per-project blinking in Panels and let |
| c4868ba2fe6e | R35 | Measure keyboard processing, UI layout and presentation alongside external p |
| ab0aa9a90c74 | R36 | Measure input-to-paint latency and cached project switching while a private  |
| 8eb092efd0f2 | R37 | Measure alternation between two loaded projects from keyboard input to the f |
| 0b95dd2776e4 | R38 | Measure process launch to the first painted QT toolbar on a private Linux di |
| a8f5b6acb949 | R39 | Use the E0 Markdown fixture and an isolated Linux window to compare input-to |
| 904a6ea61cdc | R40 | Provide a background, read-only inspection of each pinned package, including |
| 652b5007e6c0 | R41 | Stop cloning entire manuscripts on every frame. Build disposable spatial ind |
| 62e0dad3c7c5 | R42 | Measure reproducible cold layout and warm viewport queries at 1k, 10k and 10 |
| 93a2035ffd88 | R43 | Lease release during process creation |
| 8d767f53e467 | R44 | Hold project and package leases across provider execution. Reject rollback,  |
| 01450ab06cc6 | R45 | Journal provider invocation identity, generation, input revision, outcome an |
| 5945b0b4cf57 | R46 | E5 |
| 78e27ca4c31b | R47 | Show the previous activation’s exact digests and grants before desktop rollb |
| 50f5e19b56d4 | R48 | Add a manager showing provenance, effective permissions, health, active proj |
| 52f3638d7d88 | R49 | E5.82 · Script worker allocation enforcement |
| 4e87658e5e88 | R50 | Platform containment |
| 409ded2159ef | R51 | Performance gates |
| d46fda503e13 | R52 | E5.60 · Packaged component workers on desktop CI |
| c19650e9ac9b | R53 | E5.59 · Lossless Activity shortcuts |
| 3f98353a7dea | R54 | E5.58 · Preview latency breakdown |
| f7f9a331a755 | R55 | E5.57 · Cached cross-project Activity preview |
| f63468442b53 | R56 | E5.34 · Release-build input under combined load |
| cb7f4efc1917 | R57 | E5.35 · Stream-only control |
| ed012c72e5ed | R58 | E5.36 · Prioritize editor input during streaming |
| 03e0db4f508c | R59 | E5.37 · Quick Save during editing |
| 926158f11a63 | R60 | E5.38 · Reproducible inference verification |
| efe5fb6ca295 | R61 | E5.39 · Diagnose combined typing latency |
| b6d80dac530c | R62 | E5.40 · Presentation latency controls |
| 43202e0a3318 | R63 | S7 / E5.41 · Docked simulation cadence |
| ebff9432f542 | R64 | S7 / E5.42 · Low-rate simulation pacing |
| 7decef9b2402 | R65 | E5.43 · Primary window sampling |
| ad3510e1ce24 | R66 | E5.44 · In-process editing load |
| 8a3d492af041 | R67 | E5.45 / E6 · Navigate long drafts |
| 4bac2e2cb95a | R68 | E5.46 / E6 · Rust source navigation |
| ac4e95266b14 | R69 | E5.47 / E6 · Offline source highlighting |
| ea210ba88ede | R70 | E5.48 / E6 · Virtualized editor evaluation |
| 540791fbe2f2 | R70 | E5.48a · Visible text meshes |
| 642fe0b72598 | R70 | E5.48b · Desktop comparison |
| beb640d48d3f | R70 | E5.48c · Returning to a document |
| e50ecc85fcf1 | R70 | E5.48d · Paragraph edits |
| d017038baa26 | R71 | E6 |
