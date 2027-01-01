# Shell and spatial roadmap evidence audit

Read-only source and recorded-evidence audit. Register IDs below refer to `docs/implementation-register.jsonl`; PLAN labels are included where explicit. Evidence means implementation plus recorded checks, not automatic closure. No desktop interaction or benchmark was rerun for this audit.

The current host is Bevy + egui/egui_dock. Historical GPUI wording in Phase 3 describes the original design. `target/p5-rc/rc-test.log` records the workspace test run; the named passing tests below are from that log. `target/p5-rc/margin/` contains the local margin review screenshots, including undo and stale refusal. PLAN desktop observations are cited separately from automated checks.

| Register ID / PLAN line | Assessment | Source evidence | Coverage and remaining limits |
|---|---|---|---|
| `70c393feeae4` · 158 UX-A1 | Partial | desktop.rs layout menu, breadcrumb and activity navigator | PLAN UX-A1 checked; inspect remaining controls in both modes for duplicate destinations. |
| `f1a946364974` · UX-A2 | Verified | workbench/script.rs, workbench/mod.rs, desktop/project/activities.rs | owner22 custom package opened its own graph from all three destinations. Native adapters remain host-owned. See sdk/check-activity-views.py. |
| `030896470fa1` · UX-A3 | Verified | activities.rs, files/recovery.rs, desktop/project.rs | owner22 passed sdk/check-activity-mixed.py including explicit Software over Markdown across restart, then automatic file-based switching. |
| `547b5fd5cd81` · 161 UX-A4 | Evidence | PLAN UX-A4 desktop verification; desktop/project/activities.rs is_robot | Robotics navigation and review checked in isolated display per PLAN; hardware and assistive technology not exercised. |
| `e233a6951238` · 162 UX-W1 | Evidence | PLAN writer acceptance | Linux b7cca836 both themes, mouse motion, Escape and outstanding decision in target/p5-rc/quiet-final. |
| `71b421460546` · 163 UX-W2 | Evidence | PLAN writer acceptance | files.rs chapter-outline and scene status rows, drag/undo and World cards in the Breakwater run. Large project timing is separate. |
| `3bdef7ddbae1` · 164 UX-W3 | Evidence | PLAN writer acceptance | P2a named restore/recovery, conflict-preserving autosave and target/p5-rc/margin approval, undo and stale checks. |
| `a73e6b918333` · UX0 | Verified | desktop.rs theme, desktop/themes.rs, files/reading.rs, layouts.rs | Linux owner26 passed sdk/check-overview-recent.py including no-session and deleted file checks. Built-in palette contrast test checks dark and light in both tones. Custom themes and OS high contrast need separate checks. |
| `e5226f8e8a18` · 175 UX1 | Evidence | desktop/project/activities.rs activity_navigator; navigation.rs History; desktop/trail.rs | Linux owner28-zoom-v2 covers source, manuscript and Focus. Owner30-return verifies Ctrl K, Jump, Back, unsaved selection and restart. Owner31 single-frame input tests passed. |
| `df987d0f4ec2` · 176 UX1a | Evidence | desktop/activity.rs projection/bar_projection/overlays; desktop/activity/feed.rs | Linux owner27-decisions-fixed and owner30-return cover defer, stale approval, reject, interruption, peek and return. Assistive technology remains a separate check. |
| `85a29b79969d` · 177 UX2 | Partial | layouts.rs Preset/Layouts; files/focus.rs; files/page.rs apply_review | Layout tests cover independent reset, preservation and Combined; PLAN margin test covers guarded proposals. Owner31 verified Focus and Escape. Owner32 pinned a Markdown context across a switch to Rust. Owner34 and owner36 checked all six starting widths at 1× and 2×, narrow tab switching, and a saved graph pin across restart. Document pins are session-local. Linked scene and issue inspection needs further checks. |
| `cb9ace28e9ef` · 178 UX2a | Partial | files/outline.rs follow; files/ledger.rs; desktop/atlas/anchor.rs resolve | Outline stale-navigation and anchor tests pass; complete diagnostic identity and undo coverage across domains not shown. |
| `45ab6782772c` · 179 UX3 | Partial | desktop/atlas/canvas.rs; viewport/world.rs; layouts.rs missing panes | S1–S9 and [Linux panel evidence](qt-workspace-design.md#moving-a-panel) cover spatial navigation, recovery, floating geometry and three native panel types. Other panels, physical monitors and target platforms remain open. |
| `220f82e5b8e4` · 180 UX verification | Partial | PLAN UX verification; target/p5-rc/rc-test.log; target/p5-rc/margin | Local tests and margin screenshots do not establish full page-22 A–F, IME, physical high-DPI, accessibility or responsiveness qualification. |
| `ce256345b33b` · 1395  | Evidence | desktop/activity.rs bar_projection, overlays, ActivityProjection | PLAN isolated two-project failure and queue check; keyboard burst test passes. Unknown outcome/retry paths have unit evidence in PLAN. |
| `a7c960c0a983` · 1396  | Evidence | desktop/activity.rs peek_item, close_preview; desktop/activity/feed.rs | Keyboard preview identity test passes; PLAN reports pin across project switches. Removal lifecycle needs repeat on current UI. |
| `b412a048f996` · 1397  | Evidence | desktop.rs navigation; desktop/activity.rs focus_destination; navigation.rs History | PLAN two-project dirty editor return; keyboard preview and history tests pass. Provider scope checked in PLAN. |
| `c95c6ae046c6` · 1398  | Partial | desktop/activity/feed.rs poll; desktop/activity.rs projection | PLAN 20 chunks/s samples 39, 56, 72, 83.4 and 49.5 ms p95; 50 ms target inconsistent. Software-rendered shared host; no physical GPU claim. |
| `38f3c9b4226d` · 1410  | Evidence | desktop/activity.rs attention, queue, needs_attention | PLAN attention count, failure and next navigation; tests include keyboard preview. |
| `d12338278db7` · 1411  | Evidence | qt-core/src/activity.rs; activity/journal.rs Journal; desktop/activity/feed.rs | Tests records_exclude_sensitive_run_content_and_are_bounded, live_lease_is_not_recovered_and_stale_dismiss_does_not_hide_newer_run, finishes_and_recovers_only_the_latest_failure pass. |
| `4a37d6c31b08` · 1412  | Partial | desktop/activity.rs queue; desktop/activity/feed.rs dismiss | PLAN Later and restore checked; deferrals are window-local, not durable. |
| `ecf23912ed20` · 1413  | Evidence | qt-core/src/activity.rs; qt-core/src/decisions.rs Reviews; decisions/authority.rs | Recovered_and_dismissed_runs_follow_a_verified_project_move test passes; PLAN limits moves to unique verified local identity. |
| `915171a11784` · 1414  | Evidence | desktop/project/companion.rs pending_reviews; qt-core/src/decisions/authority.rs authorize/recheck/commit | PLAN collision and one-shot checks; engine::tests::desktop_successor_closes_only_superseded_pending_reviews passes. |
| `1455f3f4e1ee` · 1415  | Evidence | qt-core/src/tools/mutation.rs; qt-core/src/decisions.rs | PLAN stale write, edit, append and patch checks; test log includes checkpoint undo tests. SSH approval without revision remains blocked. |
| `b07b476b4209` · 1416  | Partial | qt-core/src/tools/mutation.rs checkpoint; decisions/authority.rs | checkpoint_preserves_writes_to_the_displaced_inode and checkpoint_undo tests pass. PLAN notes portable fallback and multi-file commits are not crash-atomic; platform paths unverified. |
| `64d878b71901` · 1417  | Evidence | qt-core/src/decisions/authority.rs; qt-core/src/decisions.rs; desktop/project/companion.rs | PLAN restart and revoked-tool checks; target/p5-rc/margin verifies stale proposal refusal. Continuation is an explicit follow-up, Pi has no suspend. |
| `dafcceeff001` · 1421  | Evidence | qt-core/src/activity.rs; activity/journal/timeline.rs | recovered_and_dismissed_runs_follow_a_verified_project_move and replacement_project_and_legacy_unidentified_events_do_not_join pass. |
| `e5f677b166e5` · 1422  | Partial | qt-core/src/tools/mutation.rs checkpoint undo | Checkpoint tests pass; Linux isolated Undo in PLAN. Portable fallback and multi-file crash atomicity remain limited. |
| `cc5634ecc4ff` · 1423  | Evidence | qt-core/src/decisions/authority.rs; qt-core/src/engine.rs; desktop/project/companion.rs | PLAN interruption and no replay; margin stale-click screenshots show guarded revision. Remote replay blocked. |
| `b1bfdd03f7af` · 1435  | Partial | desktop.rs Page/Detail; navigation.rs History; desktop/trail.rs resolve | History tests skip missing locations; PLAN Alt Left/Right and overview. SSH unavailable destination needs current end-to-end verification. |
| `2d9b3480f60f` · 1436  | Partial | layouts.rs Preset/Layouts; files/focus.rs Passage | Reset and writing_presets_keep_customizations_and_provider_identity_across_reloads pass; stale passage test passes. Light/dark keyboard contrast not measured. |
| `788c78257019` · 1440  | Evidence | navigation.rs History back/forward; desktop/trail.rs | traverses_multiple_steps_and_clears_forward_on_new_visit and skips_missing_locations_without_losing_reachable_history pass; PLAN overview. |
| `44772450a054` · 1441  | Partial | layouts.rs Layouts, Preset | Tests exercise custom geometry and reset; PLAN explicitly refers to GPUI, current implementation uses egui_dock, with isolated restart evidence. |
| `8053fed998ab` · 1451  | Open | PLAN Phase 1 performance baseline; desktop/activity/feed.rs | No hardware-accelerated otherwise-idle benchmark in cited evidence. Repeat two-stream test and investigate p95 variance. |
| `234fdd7a8f14` · 1453  | Partial | desktop/atlas/storage.rs; desktop/atlas/anchor.rs; desktop/atlas/canvas.rs | Camera fit/zoom, unique anchor and placement tests pass; PLAN S1–S5 persistence. Repeat two-project draft and provider-scope check with bookmarks. |
| `52cf513fc6d2` · 1454  | Partial | desktop/atlas/canvas.rs Camera zoom/advance_camera | zoom_keeps_pointer_over_same_world_point_at_both_limits passes. PLAN S7 leaves measured cadence open; no paired load latency/memory comparison found. |

## Interpretation

The 36 pending register entries comprise 14 redesign entries and 22 phase entries, including subordinate checks. The register status is administrative and does not itself contradict checked PLAN entries. Retain partial/open rows until the missing acceptance evidence is recorded. File paths in the table are relative to `crates/qt-app/src/` unless prefixed with `qt-core` or identified as PLAN/log paths.

## Page 22 desktop checks

These follow-up runs use disposable projects and isolated Linux X11 displays. The table distinguishes the joined scenario from independent checks. Build numbers refer to local binaries under `target/p5-rc`.

| Handover check | Observed behavior | Scope |
|---|---|---|
| A · First launch and resume | On build 255, `check-overview-recent.py` closed two tabs, restored recent work after restart, showed [recovery for a missing file](workspace-examples/ux-missing-file.png) without recreating it and respected no-session startup. | Separate from scene and viewport restoration. |
| B · Cross-project work | `check-activity-mixed.py` uses two local providers. A failed conversation and a Rust edit awaiting approval remain visible while the author works elsewhere. | The Rust fixture exercises an edit. The subsequent joined run below adds a real build and a Research approval. |
| C · Navigation | Build 255 passed `check-focus-layout.py` including Escape with a popup. See the joined run below for the Reference selection. | Earlier spatial scenarios cover camera and text zoom independently. |
| D · Review integrity | On build 258, `check-margin-note.py` accepted two changes, undid both and refused a stale edit. With `--reject` it [kept one change and dismissed the other](workspace-examples/ux-rejected-change.png), then restored the original bytes on undo. `check-passage-review.py` exercised a single read-only Fiction request at 980×720, excluded the hidden link target and returned to the selection. | Disposable copy of the existing draft for the margin edits. Loopback providers only. |
| E · Layout and theme | Build 255 exercised six keyboard presets, independent reset, dark and light themes, native Navigator and Companion windows and drag-back on virtual X11. | Physical mixed-DPI screens and other operating systems still need verification. |
| F · Input and load | Build 255 passed formatted Cangjie composition, cancellation, commit and undo plus Hebrew and Arabic selection and replacement. [Separate concurrent load samples](workspace-examples/e577/integrated-load.json) with 1,200 indexed files, local inference and streams missed the 25 ms goal. Reference p95 values were 52.35, 49.58 and 63.12 ms. The viewport measured 50.37, 49.68 and 65.01 ms. | These samples cannot establish target hardware scanout latency, screen reader coverage or sustained 60 Hz animation. |

### Joined three-project run

Build 259 (`4de68851eefec3e0557e7fb8529840d3384f54db520c1d53724af895a32e199c`) passed `python3 sdk/check-activity-mixed.py target/p5-rc/owner259-qt target/p5-rc/owner259-research --research target/debug/qt-cli`. The two providers received their own models and credentials. Breakwater retained its position and unsent chat after the Rust review jump. In the third project, the Research layout hosted the formatted Markdown editor with a pinned Source reference. On build 255, Ctrl+C after Focus returned the clipboard sentinel. On 259, the [same S selection](workspace-examples/ux-research-return.png) copied correctly before and after F10 and Escape. Restart restored Evidence (1). After revocation and restart, [the slot stayed in place](workspace-examples/ux-research-revoked.png) with both attention items visible. All three source files retained their original bytes. The separate `check-focus-passage.py` run covered typing, bold, undo and redo inside the passage.

Build 263 repeated the joined run with `--jobs`. It compiled and executed a disposable Rust program after explicit approval. [The completed command](workspace-examples/ux-reviewed-build.png) reported LOCAL_BUILD_OK and retained its request in the history without a pending warning. The two separate edits, including [the Research request](workspace-examples/ux-research-approval.png), stayed unapproved alongside the failed provider. Restart and revocation kept all three attention items. The independent cross-thread approval, rejection and undo run also passed.

## Native Wayland chat input

On the Linux desktop built as `961c4d820e11`, a private GNOME session exposed the composer as a focused AT-SPI entry named **Message qt**. Before the fix the entry had no name and the harness had to infer its identity from its position. [The composer check](../sdk/check-wayland-composer.py) located the named entry again after each change. It typed `read @notes.md`, moved to the beginning, checked selections growing from one through four characters, replaced the first word with `check` and submitted by keyboard. The loopback provider received one request containing one copy of the marker from the original Markdown. Disk bytes were unchanged.

The run used a private D-Bus session and virtual Mutter monitor. The accessibility bridge emitted signature warnings while the named focus, text and selection queries succeeded. The check covers the accessible interface and submitted request. Physical speech output, IME candidate positioning and physical scale changes require separate checks.

## Packaged two-stream workload

Built from the working tree based on `5d69156` with the normal desktop features, optimized code, LTO disabled and 16 codegen units. Debian package SHA-256 `00a538f89e7bc23eb39a66548fa478cba6a1ee0605edc76a116699cfe8dfa3e5`. Its extracted executable matched the release output byte-for-byte at `10acb2465824ac25e4de72938408662aa31ceb161122a874469eb4851bec9c2a`. This package predates the composer accessible name and taller Publisher menu. It remained local.

```sh
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
bash packaging/scripts/package.sh --formats deb --dist "$PWD/target/local-package"
dpkg-deb -x target/local-package/*.deb target/local-package-root
for hz in 60 120; do
  for repeat in 1 2 3; do
    env -u WAYLAND_DISPLAY python3 sdk/measure-zoom-load.py target/local-package-root/usr/bin/qt \
      "target/streams-$hz-$repeat" --driver nvidia --hz "$hz"
  done
done
```

The harness uses the NVIDIA Vulkan ICD, verifies the application loaded that driver and opened a device, and requires one NVIDIA adapter. The RTX 5080 ran driver 595.112.07. The 1320 × 880 window ran on a private Xvfb display. Each run starts two independent local replies at 20 chunks per second. The early reply crop excludes the user bubble, status and composer. The input check waits for ink from the new character. A second crop observes map movement and the test checks the persisted scale after every wheel input. Each run compares both complete saved replies against their respective streams. Latencies are input to observed pixel change. These figures do not include physical scanout.

Each run supplied 18 glyphs before zoom, 18 wheel steps and 18 more glyphs after returning. With 18 samples, nearest-rank p95 is the slowest observation. The table pools the three runs at each setting to give 54 observations per column, in milliseconds.

| Requested Xvfb rate | Before median / p95 | Map median / p95 | After median / p95 | Glyphs above 50 ms |
| --- | ---: | ---: | ---: | ---: |
| [60 Hz samples](workspace-examples/packaged-load/streams-60.json) | 44.01 / 49.02 | 29.34 / 44.64 | 43.37 / 48.63 | 0 / 108 |
| [120 Hz samples](workspace-examples/packaged-load/streams-120.json) | 43.75 / 48.32 | 28.67 / 40.82 | 44.69 / 49.85 | 4 / 108 |

Every run observed 40 visible reply changes during the two seconds containing 40 incoming chunks. This is a count comparison. It does not prove a one-to-one mapping or bound generation-to-pixel latency. All twelve saved replies matched, with 688–691 chunks per stream. All six 60 Hz typing batches had a p95 below 50 ms. Four of the six 120 Hz batches crossed that threshold, reaching 51.49 ms. Variation in this small sample is sensitive to individual frames. The least busy run (7.3% busy CPU across 24 logical CPUs) also crossed the threshold before and after zoom. Aggregate CPU load alone cannot explain the misses. A separate isolated desktop check overlapped parts of the series. A fully idle, dedicated physical display run remains outstanding.

### Packaged Portfolio motion and power

Run `python3 sdk/measure-portfolio.py target/local-package-root/usr/bin/qt --seconds 8 --hz 60 120 --nvidia-power`. The [two raw records](workspace-examples/packaged-load/portfolio.jsonl) include all 200 ms board samples relative to the start of each interval. The measurement uses the five-project scene without concurrent test windows. Idle CPU is QT process CPU time divided by four seconds of elapsed time, expressed as a percentage of one core.

| Requested rate | Grid and title changes/s | p95 interval | Idle CPU | Idle board mean | Pan board mean |
| --- | ---: | ---: | ---: | ---: | ---: |
| 60 Hz | 59.25 | 20.80 ms | 5.7% | 34.62 W | 33.83 W |
| 120 Hz | 59.12 | 20.65 ms | 8.2% | 33.46 W | 33.89 W |

Both runs sampled 1,920 times during the pan. The two strips changed together in all observations. Camera coordinates and the original pixels returned to their initial state. Minimap navigation also passed. The visible cadence remained near 59 Hz even when Xvfb requested 120 Hz. That helps explain why doubling the requested rate did not halve input delay. The four-second idle window includes an early power spike. The board also drives other workloads. These readings cannot establish a per-application energy difference or certify physical 120 Hz presentation.

## Repainting Assistant replies

The desktop previously retained the Markdown syntax tree but rebuilt paragraph styling, list labels and project links on each paint. Each cached block now retains prepared text and links. A changed reply, font, colour, workspace root or loss of local file access rebuilds the entry. Width, scaling, selection and keyboard interaction remain with egui on each paint. The link target is a relative path and line. Opening it still goes through the editor's guarded file loader.

The [paired Linux measurements](workspace-examples/packaged-load/reply-widget.json) used the same 32 formatted replies, a 640-point clip, twenty warm-up frames and 200 measured frames per combination. The last reply appended one word per frame in the streaming cases. Eight alternating pairs ran pinned to logical CPU 12. Each cell below shows median and nearest-rank p95 in **microseconds** for the CPU-side egui pass, with 1,600 samples per cell. The two versions produced the same final layout heights in all four cases.

| Width | Reply | Earlier | Prepared |
| --- | --- | ---: | ---: |
| 380 | Unchanged | 181 / 201 | 155 / 175 |
| 380 | Growing | 349 / 443 | 323 / 413 |
| 540 | Unchanged | 190 / 243 | 158 / 184 |
| 540 | Growing | 347 / 435 | 322 / 421 |

Run the focused probe with the following command.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo test --locked --release -p qt-app --bin qt -j3 measure_reply_repaint -- --ignored --nocapture
```

The median savings are 0.025–0.032 ms. That is too small to explain the gap to the 25 ms input target. The probe excludes the rest of the desktop, compositor, GPU and display. The unoptimized desktop builds `1da3518c` and `54a4d349` matched pixel for pixel in the 355 × 635 completed and reopened Develop transcript crops. Four pixels differed during streaming and during tool execution. The updated Compose check passed at 380 points and 2× scale with all four tool results after reopening.

### Packaged transcript and zoom checks

The working-tree Debian package `1c78c97225ce` contained desktop `74bd39a5ce18`, byte-identical to the optimized Linux output. The build used normal desktop features with LTO disabled and 16 codegen units. On a private X server, `sdk/check-transcript-links.py` reopened a saved assistant reply, [copied “Harbour”](workspace-examples/packaged-load/reply-selection.png) and offered just one file action. [Open Notes.md · line 3](workspace-examples/packaged-load/reply-link-jump.png) selected “three”. Replacing that selection changed only line three on disk. The parent-directory link offered no action. The outside file was unchanged.

All eight live and reopened checks passed on the extracted desktop with `sdk/check-assistant-transcript.py`. Develop and Compose each ran at 380 and 540 points at both 1× and 2×. Each checked four results and the edit diff. The older-row control passed. The first history run stopped scrolling with message 049 visible at the top. After waiting for the page switch and checking the actual boundary before advancing, the same executable showed message 037, returned to 084 and forked at the original prompt. The saved parent remained byte-identical.

The same executable ran the [two-stream workload](#packaged-two-stream-workload) three times at each requested rate in alternating order. The RTX 5080 ran driver 595.112.07. Each column below pools 54 input-to-pixel observations in milliseconds. The last column combines typing before and after the Portfolio visit.

| Requested rate | Before median / p95 | Map median / p95 | After median / p95 | Glyphs above 50 ms |
| --- | ---: | ---: | ---: | ---: |
| [60 Hz](workspace-examples/packaged-load/reply-60.json) | 28.60 / 94.80 | 28.09 / 118.91 | 29.49 / 124.54 | 20 / 108 |
| [120 Hz](workspace-examples/packaged-load/reply-120.json) | 30.06 / 93.07 | 31.88 / 123.98 | 31.47 / 101.97 | 20 / 108 |

All twelve final transcripts matched their own streams. The early two-second windows contained 40 chunks each and 38–41 observed pixel changes. Changes can be coalesced or reflect multiple paints, so the counts do not measure delivery delay. Host CPU use ranged from 21.21% to 63.13%, with unrelated activity on this shared machine. Both groups missed the 25 ms typing goal. Comparing them with the earlier packaged series cannot isolate the effect of the formatting cache. A dedicated-host repeat and physical presentation check remain open.

### Scheduler observations during the two-stream workload

Add `--scheduler-trace` to `sdk/measure-zoom-load.py` to read Linux scheduler counters before dispatch and after detecting the changed pixels. The clock for the latency result starts after the first read and stops before the second. Each record carries its phase, input index, elapsed time, main thread and sampler CPU times, runnable queue delays and timeslice counts. The harness rejects missing or mismatched observations and non-monotonic counters.

[Two additional runs](workspace-examples/packaged-load/reply-scheduler.json) on the same extracted executable recorded all 108 inputs with both saved transcripts intact per run. The host was 47.40% and 53.61% busy. Across the 35 keystrokes under 50 ms, median input latency was 23.10 ms and the two threads each had a median queue delay of zero. For the other 37 keystrokes, median latency was 93.80 ms, median main-thread queue delay was 0.174 ms and median sampler queue delay was 0.667 ms. The slowest individual sampler wait was 54.609 ms. Eight of 36 wheel actions took at least 50 ms, with median sampler delay of 9.443 ms.

Queue delay on these two threads alone does not explain the typical slow sample. The sampler itself could contribute to individual outliers. These are counter differences around each event, with up to 0.191 ms between the initial timestamp and dispatch. The counters do not measure sleeping, lock waits, render workers, GPU queues, the X server or physical presentation. A scheduler counter may also include waits that began outside the interval. Do not subtract these figures from the observed latencies.

### Chat input frame timings

On Linux, run the packaged desktop with two 20 Hz loopback replies. Measure 18 composer keystrokes before visiting Portfolio and 18 more after returning. For each key, match one ordered Bevy frame to the first sampled glyph change. Keep the 18 wheel actions separate. The verifier now requires exactly one saved reply under each project's session, with the length of its own stream. Earlier checks compared the two lengths as a set and could miss a swap.

```sh
for mode in auto fifo; do
  env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-zoom-load.py "$QT" "$OUT/$mode" \
    --driver nvidia --hz 60 --frame-trace --scheduler-trace --present "$mode"
done
```

The 120 Hz request used the same command with `--hz 120` and no presentation override. The [raw samples](workspace-examples/packaged-load/reply-frames.json) use packaged build `74bd39a5ce18` on the RTX 5080. The scheduler's `sampler` field records the Python thread reading X11 pixels. Render timings span Bevy's render system on the CPU, including any waits. The signed residual can be negative when X11 exposes pixels before that system returns. No GPU timer or monitor scanout is implied. A preliminary 60 Hz run used the older transcript comparison and is excluded.

Each row combines 36 keys. Handoff and render are the intervals on the actual nearest-rank p95 key. Times are milliseconds.

| Xvfb request | Presentation request | Host busy | Median | p95 | Handoff | Render | Keys above 25 ms |
|---|---|---:|---:|---:|---:|---:|---:|
| 120 Hz | Default | 8.30% | 22.69 | 35.20 | 14.65 | 14.94 | 16 |
| 60 Hz | AutoNoVsync | 5.92% | 26.84 | 36.44 | 14.77 | 14.60 | 21 |
| 60 Hz | FIFO | 5.62% | 24.69 | 46.14 | 15.40 | 14.89 | 17 |

All six replies matched the correct project. In all three p95 samples the main schedule took under 3 ms. Between the end of that schedule and extraction the application spent another 14.65–15.40 ms, then 14.60–14.94 ms around rendering. FIFO also spent 10.80 ms between key injection and the first schedule probe. This points to frame timing as a priority for physical testing. A driver may fall back from the requested presentation mode. Keep the default while the 25 ms goal and dedicated-host qualification remain open.

### Render thread comparison in chat

Keep the pipelined renderer. Across [six alternating optimized runs](workspace-examples/packaged-load/render-thread-pairs.json) on Linux, disabling Bevy’s render thread reduced the time waiting for extraction on the p95 key. It also increased the median delay before the application started handling a key. Overall typing latency stayed above the 25 ms target.

| Rendering | Keys | Median typing (ms) | p95 typing (ms) | Median dispatch (ms) | Handoff on p95 key (ms) | Median wheel (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Pipelined | 108 | 25.67 | 35.02 | 1.76 | 14.88 | 30.77 |
| Serial | 108 | 26.64 | 35.40 | 7.68 | 0.26 | 25.77 |

The p95 key still spent 15.55 ms or 15.11 ms around rendering, respectively. For each run, `stage_samples` in `sdk/measure-editor.py` matched one ordered frame to each of 36 key observation windows. The chat strip also changed in all 216 reply progress intervals. The p95 values use the nearest rank across the 108 keys for each renderer. Both projects retained their exact replies across every run. No measured key exceeded 50 ms. Host busy time ranged from 5.35% to 7.17%. These are isolated X11 observations with an RTX 5080 and a requested 60 Hz refresh. They do not measure a physical display or establish dedicated-host performance.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-zoom-load.py QT OUT --driver nvidia --hz 60 --frame-trace --scheduler-trace` with a fresh directory per run. Add `--serial` for the diagnostic. The harness verifies Bevy’s named render thread at the beginning and end of each traced run. Order was pipelined, serial, serial, pipelined, pipelined, serial on build `401b9f0dd9bb`. The flag has no effect on ordinary launches.

### Composer wake comparison

While typing in a document, QT drains conversation events on each input frame and on its 100 ms interactive timer. For this experiment the active chat composer requested the same policy for 400 ms after each text edit. It retained immediate wakes for other workers. Both optimized builds came from extracted Linux Debian packages. The control included the footnote revision UI. The [six recorded trials](workspace-examples/packaged-load/composer-wakes.json) used 60 Hz Xvfb with a FIFO request on the RTX 5080. Trial order was control, candidate, candidate, control, control, candidate. An earlier control process terminated before the fifth result. Only the unfinished pair was rerun.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-zoom-load.py "$QT" "$OUT" \
  --driver nvidia --hz 60 --present fifo --frame-trace --scheduler-trace
```

Each build had 108 timed keys and 54 wheel actions. The benchmark sampled the reply body between keystrokes, excluding the caret, spinner and controls. It changed in all 216 intervals. Every saved reply matched its project's expected chunk count. These checks establish progress and completeness. They cannot measure each chunk's display delay.

| Build | Median ms | p95 ms | Above 25 ms | Handoffs above 8 ms | Host busy |
|---|---:|---:|---:|---:|---:|
| Control `5f52b75c0713` | 28.34 | 36.87 | 69 | 31 | 11.98–25.64% |
| Candidate `afd308ad6b65` | 21.83 | 51.92 | 48 | 20 | 18.69–34.85% |

The candidate improved median latency and reduced long handoffs. Its p95 was higher in all three pairs, including the reversed pair with similar host CPU use. The workload ran on a shared host, so this comparison cannot isolate the effect of the scheduling change. Reverted the candidate and retained the progress checks. The 25 ms target remains open.

### Earlier renders during chat input

In [three optimized Linux trials](workspace-examples/packaged-load/chat-prior-frames.json), all 33 keystrokes with an earlier render still outstanding when the application finished its main schedule took over 25 ms to appear. All 20 keys with no earlier work at either checkpoint stayed under 25 ms. The remaining 55 keys arrived during rendering, but the earlier work finished before handoff. Of those, 27 exceeded 25 ms.

| Earlier frames at input | Still pending at handoff | Keys | Median (ms) | p95 (ms) | Median handoff (ms) |
|---:|---:|---:|---:|---:|---:|
| 0 | 0 | 20 | 18.88 | 20.65 | 0.21 |
| 1 | 0 | 55 | 24.77 | 31.08 | 0.16 |
| 0 | 1 | 10 | 33.73 | 36.00 | 14.78 |
| 1 | 1 | 15 | 31.38 | 33.39 | 14.22 |
| 2 | 1 | 8 | 37.91 | 45.07 | 14.58 |

Overall p95 was 36.20 ms. Typing took a median 26.54 ms. Each keystroke matched an observed change and a render trace. The visible reply changed in every sampled interval, all six responses matched their project, and all 54 wheel actions moved the camera in the expected direction. Host CPU use was 6.07–6.78%. Run each trial in a fresh output directory.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-zoom-load.py "$QT" "$OUT" \
  --driver nvidia --hz 60 --frame-trace --pending --scheduler-trace
```

The two checkpoints use input injection and Bevy’s Last schedule. A frame counts from Last until the CPU render system returns. A previous frame can reach Last between those checkpoints. The remaining interval is measured to the latest previous return. This cannot establish GPU queue depth or physical scanout. For the 55 keys whose prior work cleared by handoff, median dispatch took 7.24 ms. Reducing handoff alone would leave substantial dispatch delay. Keep both stages in future comparisons and retain the 25 ms target.
