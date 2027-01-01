# Spatial S1–S4 live-code audit

Read-only evidence audit of the checked PLAN claims. This records implementation
evidence and remaining qualification gaps; it is not an independent sign-off of
the Xvfb/manual results in `PLAN.md`.

| Claim | Live evidence | Tests/evidence found | Gaps or limits |
|---|---|---|---|
| S1 spatial memory: pan/zoom, fit, cursor-anchored zoom | `crates/qt-app/src/desktop/atlas/canvas.rs`: `advance_camera`, pointer drag handling, `Camera::zoom`, Fit action and `Camera::fit`; `atlas/storage.rs` validates and persists camera/marks | `canvas.rs`: `fit_contains_all_outer_cells_and_reopens_at_the_same_scale`, camera zoom preservation tests | No live-code proof here of restart persistence integration or the accessible list alternative; those remain manual/integration claims. |
| S1 placement lifecycle and bounded collection | `canvas.rs`: `PAGE_SIZE`, list pagination, `DetailPage`, page-local rendering; storage validates finite camera/positions | `canvas.rs`: `distant_pages_partition_uneven_sources_without_scanning_the_prefix`, `later_graph_pages_rebase_only_visible_links` | The claim covers 1,000-project performance and registration/removal lifecycle; no benchmark or end-to-end test was found in this batch. |
| S2 semantic zoom/detail | `canvas.rs`: scale threshold `REGION`, project/detail cards, activity/resources/dependencies/knowledge lenses, explicit zoom controls and independent graph opening | `canvas.rs`: page-local edge/index tests and camera motion test | Real workspace data freshness and no-repeat-scan behavior depend on higher-level project/index code not audited in this batch. |
| S2 keyboard placement/navigation | `canvas.rs` contains keyboard/list/card controls; `desktop/project.rs` routes detail actions | PLAN cites an egui regression and Xvfb verification | No direct test symbol for Shift+Arrow placement was located in the inspected files; persistence and input-field exclusion remain evidence claims. |
| S3 camera/bookmark storage | `atlas/storage.rs` validates camera and stored marks; `atlas/anchor.rs` resolves bookmarks by unique text/caret context and reports ambiguity/missing targets | `anchor.rs` contains anchor resolution tests; storage/canvas include camera reload tests | Bookmark navigation integration and stale destination handling span desktop navigation/files and were not independently reverified here. |
| S4 overlays/lenses/decisions | `canvas.rs`: `Lens::ALL`, activity open, resources inspector, graph open for Dependencies/Knowledge; `inspector.rs` handles lens/project context | PLAN manual evidence reports activity/Resources/graph behavior | Cross-runtime scheduling, larger graph navigation, and real index freshness are explicitly outside the S4 manual check. |
| S4.1 live relationship lenses | `canvas.rs` exposes Refresh and page clamping; lens rendering is keyed by project/lens/page | PLAN reports filesystem/index-generation tests and Linux Xvfb checks | Native macOS/Windows/network-mounted filesystem behavior remains unverified per PLAN; no new independent audit performed. |
| S4.2 project subagent capacity | `canvas.rs` Resources path opens project controls; `desktop/project.rs` exposes worker/budget state | PLAN reports independent-budget and queued/cancellation tests | Nested/remote scheduling, provider quotas, FIFO guarantees, and native-platform cadence are explicitly not covered by PLAN evidence. |

## S5–S9

| Claim | Live evidence | Tests/evidence found | Gaps or limits |
|---|---|---|---|
| S5 verification | `desktop.rs` owns Portfolio navigation/history; `atlas/storage.rs` owns persisted map state; `atlas/anchor.rs` owns bookmark resolution | PLAN records isolated Xvfb checks for navigation, persistence, filtering, drag/zoom, bookmarks and background activity | This audit did not rerun the display checks, accessibility checks, or native IME/physical screen-reader checks. |
| S6 composition | `desktop/project.rs` keeps dock layouts, `manuscript`, files and assistant together; `atlas/inspector.rs` is camera-independent; `desktop/atlas/canvas.rs` opens graph/resources/activity destinations | PLAN reports Combined layout, two graph lenses, Write/Develop presets and restart persistence | Arbitrary plugin renderers remain unverified; no independent code proof here of every plugin-permission migration path. |
| S7 rendering/cadence | `crates/qt-app/src/viewport/world.rs` and Bevy viewport code provide camera/render-target lifecycle; `canvas.rs` requests reduced-motion and camera transition cadence | PLAN reports requested 30/120 Hz, hidden-tab suspension and reduced-motion checks | PLAN item S7 remains unchecked. Physical frame delivery, battery use, concurrent-load behavior and the original host-owned kinematics preview remain open; no sign-off is warranted. |
| S8 domain extensions | Domain surfaces are represented in project/viewport and package workbench modules; `desktop/project.rs` routes registered surfaces and views | PLAN records S8.1–S8.5 isolated package tests/manual checks, including grant mismatch, telemetry, OBJ preview, timeline and workflow inspection | Hardware/device integration, external telemetry, general workflow authoring and automatic provider-job correlation remain explicitly open. |
| S8.1 mixed package docks | Workbench registration/permission routing is used by project dock composition; package surfaces are kept separate from editor state | PLAN records independent grants, revoke/reload, project isolation and stale/closed/restored evidence links | No physical robot, external provider, or live device coverage; telemetry is transient. |
| S8.2 live joint telemetry | Package telemetry implementation/tests are referenced by PLAN (`qt-extensions/src/workbench/telemetry/tests.rs`); lifecycle claims include stop/hide/reload/revoke | PLAN records bounded snapshots, sequence/key rejection, silence, socket release and restart-without-listening | Hardware timing and physical-device behavior are not covered. |
| S8.3 game asset preview | PLAN identifies the package 3D surface and Bevy Mesh3d/StandardMaterial path; project dock keeps it independent from graph/simulation | PLAN records invalid-face/over-limit handling, stale/revoked source, camera isolation and hidden-target release tests | Physical GPU latency, memory and packaged-binary cost remain unmeasured; external material/texture/script reads remain deferred. |
| S8.4 execution timeline | PLAN records package timeline journal projection with project/correlation scoping and terminal/review retention | PLAN cites journal tests for rollover, terminal-without-start and dismissed reviews plus isolated keyboard/navigation checks | Tool-step timing and durable workflow dependencies are explicitly outside this view. |
| S8.5 workflow inspection | PLAN records read-only package workflow inspection with dependency validation and active-owner snapshots | PLAN cites SDK conformance and manager integration checks for legacy/malformed edges, isolation and disable/re-enable | This batch did not independently inspect the package implementation; claims remain based on PLAN evidence, not a fresh sign-off. |
| S9 save recovery | Map persistence is centralized in `atlas/storage.rs`; canvas updates map state and storage snapshots | PLAN reports forced atomic publication failure, retry with latest snapshot (including hidden map), and permanent-failure messaging | No new test symbol was located in the inspected atlas files; recovery behavior is not independently reverified here. |

### Retry validation

Initial S8/S9 audit status: no additional source defect was confirmed in this
batch. S8 implementation claims remain partly PLAN-backed (the package
surfaces/tests were not re-inspected here). S9 has an explicit retry path:
`desktop/atlas.rs::retry` marks the latest state dirty after a writer failure,
and `desktop.rs` handles `WriteReport::Atlas` by invoking it, including when the
map is hidden; the remaining gap is independent re-execution of the failure
fixture, not an identified code mismatch.

## Integrated Linux recheck

Owner104 passed the Atlas tests for pointer anchoring, movement during a transition, repeated keyboard placement, project replacement, large Fit and detail pagination. The keyboard regression is `focused_detail_moves_with_repeats_without_leaving_its_project_or_losing_focus`. The storage regression `failed_flush_requeues_the_latest_map_snapshot` checks the latest queued map on failure. The anchor test covers unique versus ambiguous matches.

For S4, the active inspector reads and updates the selected runtime’s budget. The shared persistent and synchronous launch and held-host-permit tests passed. Graph subscription tests passed obsolete-work suppression, hidden release and manual recovery. These supplement the earlier two-project Linux desktop evidence in PLAN.

For S8, the current host dispatches registered surfaces in `desktop/project.rs`. Telemetry and workflow require the matching bound view. Execution uses the current project identity and checks recording policy. Rechecked the original Combined, Mixed, telemetry, mesh, workflow and slots captures against these paths. The current suite passed telemetry isolation and revocation, OBJ bounds and geometry, retained timeline decisions, legacy identity separation and workflow readback revocation. The original screenshots establish the earlier desktop behavior. They do not show the new shell or establish hardware performance. S7 remains open.


Owner104 `sdk/check-spatial-packages.py` put Development, Robotics, Research and Timeline in Combined, edited the Markdown file, started the local arm and revoked Robotics with a second manager. Reload kept the unavailable slot and activation restored the simulation with the edit and reference intact. The graph was empty in this run and the timeline was a tab. The populated graph and timeline evidence comes from the earlier desktop checks.

Owner106 `sdk/check-spatial-workspace.py` reproduced and then verified the fix for the nested Bookmarks menu. A forced publication failure followed by further placement changes and leaving Portfolio retried the latest map. The next launch preserved the positions. Saved map-home, changed zoom and lens, restarted and recalled the original camera and lens. Removing a bookmarked document while closed and trying to recall it from both Portfolio and another editor reported the missing file without changing location or creating a replacement. This rerun does not cover removed thread or project identities.
