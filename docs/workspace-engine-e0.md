# E0 · Desktop ownership and editor feasibility

The first boundary is a live, local text document. A dock tab may disappear, float or move while a save is running. It has no authority to dispose of the draft. A project owns its document store for the lifetime of the open workspace.

## Current owners

| Concern | Source of truth | Desktop adapter |
| --- | --- | --- |
| Project and disk access | `qt-core/src/projects.rs` provides `ProjectStore`. `editor_files.rs` provides `EditorFiles` for confined paths, UTF-8 and size checks, baseline comparison and atomic save. | `qt-app/src/desktop.rs` opens projects. `files.rs` runs disk work on workers and coordinates manuscript version operations. SSH state directories stay inaccessible to the local editor. |
| Live documents | `qt-core/src/documents.rs` provides `Documents`, `Document`, `Revision` and `Save`. | `Files` holds the store, selected path and ordered inactive paths. `EditorBuffer` adapts egui character edits. The editor widget owns cursor, selection and undo. |
| Conversation | `qt-core/src/engine.rs` creates, opens and forks conversations. `qt-runtime/src/runtime.rs` attaches services and activates the shown session. | `desktop/project.rs` retains workspaces and threads and routes incoming events by session. `chat.rs` presents the transcript and composer. |
| Review and recovery | `Conversation` validates mutation ownership through `decisions.rs` and the mutation queue. `activity.rs` records run and decision leases. | `chat.rs` requests approval or rejection. `desktop/activity.rs` surfaces interrupted work. Selecting a dock or changing a document revision never grants authority to apply a proposal. |
| Extension calls | `qt-runtime/src/thread_hosts.rs` tracks per-session hosts. `Runtime::activate` selects the shown one. | `services/extension_ui.rs` presents extension requests. An extension does not own editor text or get a mutable document reference. |
| Dock and navigation | `qt-app/src/layouts.rs` stores per-project preset trees. `navigation.rs` tracks destinations. | `desktop/project.rs` renders pane handles. Closing Editor detaches the view. Closing an individual document explicitly asks the store to release a clean, idle buffer. |

Paths in the table are relative to `crates/`. The Pi [session contract](../reference/pi/packages/coding-agent/docs/sessions.md) and [SDK runtime contract](../reference/pi/packages/coding-agent/docs/sdk.md) remain unchanged. Desktop document state stays outside the Pi session tree.

## Revision and save rules

1. Use the canonical local project root and the relative path returned by `EditorFiles` for identity. Opening an already loaded path reuses its live text. A new session for a closed path has a fresh token, which also separates egui undo histories.
2. Apply a mutation only against the expected buffer revision. Typing, replacement, undo and clean reload invalidate older edit preconditions. Reading text for a frame does not change its revision.
3. Capture the disk baseline and exact requested text at Save. Serialize writes per document and retain only the latest explicitly queued save. A matching successful acknowledgement changes the baseline without replacing later edits. A failed write leaves the live text available for recovery.
4. Associate external reads with the disk generation, independently of typing. Ignore observations from before a save or reopen. Reload clean buffers, flag conflicts for divergent edits and keep both versions intact. The filesystem check still runs at write time.

## Limits before E1

Path identity does not follow a rename. Revisions are process-local and cannot authorize a durable job after restart. The store is in memory and provides no crash recovery for unsaved text. A future provider must use a host operation with explicit project authority. It cannot treat a revision as a permission. Missing-plugin placeholders, independent view instances and durable artifact IDs remain E1 work.

The current editor uses a contiguous string and egui TextEdit. The adapter avoids copying text to a second editor model on every frame. Layout, undo history and text shaping are still widget concerns. The core has Rust definition and reference helpers in `editor_lsp.rs`. E5.46 connects these helpers to explicit Rust editor commands. Keep the component decision open pending accessibility, input and large-file measurements.

## First editor measurements

Linux debug build, Intel Core Ultra 7 270K Plus, NVIDIA GeForce RTX 5080 with driver 595.112.07, Vulkan, isolated 1320 × 880 Xvfb display. Used copies of real files, two open projects, one window and no active chat stream. The application and file were already open. These samples exclude cold startup and initial layout.

| Project file | Mode | Size in bytes | Median | p95 |
| --- | --- | ---: | ---: | ---: |
| `crates/qt-core/src/engine.rs` | Develop | 177,584 | 86.5 ms | 123.1 ms |
| `workspace-engine-architecture-plugin-handover.md` | Write | 98,733 | 99.7 ms | 159.9 ms |

Each sample measures XTest key injection to the first visible change in a strip of text on the first line, away from the blinking caret. Poll the X11 window every 2 ms. Insert a lowercase w at the start, wait for paint, remove it with Backspace and wait for paint before repeating. Discard two warmups and report 20 insertions per file using nearest-rank p95. This includes rendering and display latency. It does not isolate buffer mutation time.

Both cases warrant profiling before committing to a production editor. The GPUI baseline measured a composer under streaming load on a different display. It cannot establish an editor regression or a speedup. Next, repeat in release mode with matching file sizes and window geometry, separate layout time from redraw scheduling, and test cold open, scrolling, IME and assistive technologies. Keep the editor choice open.

## E0 decision and E1 entry

**Proceed with the Bevy shell, docked camera and project document service. Keep egui TextEdit as an interim adapter.** The desktop can host the E1 document and graph workflow. The measurements below do not support freezing TextEdit as the production IDE and long-form writing editor or claiming full accessibility. A replacement must consume the same project documents, preserve revision checks and expose text, caret, selection and composition to assistive technology.

### Optimized editor results

Used the same Intel Core Ultra 7 270K Plus and RTX 5080 with Vulkan on an isolated Linux Xvfb display. Built with `cargo build --release -p qt-app`, overriding release LTO to false and codegen units to 16 for local profiling. This is an optimized development benchmark, not the packaged binary. The 1320 × 880 window was warm. First open means the first click on a file in that session, with no OS cache flush. First open and wheel-to-visible-scroll are single observations. The other columns use two discarded warmups and 20 first-line insertions as above.

| File and mode | First open | Wheel | First run median / p95 | Instrumented median / p95 | Widget median / p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rust, Develop | 59.7 ms | 50.4 ms | 36.9 / 46.2 ms | 50.8 / 118.4 ms | 7.7 / 9.9 ms |
| Markdown, Write | 55.2 ms | 44.6 ms | 38.4 / 45.7 ms | 39.4 / 45.7 ms | 2.8 / 3.5 ms |

The second run used system font fallbacks, active AT-SPI and `QT_EDITOR_TIMINGS=1`. This opt-in trace prints microseconds only on changed frames. It measures the synchronous editor call, including layout, input and widget work. It excludes the wait for a frame and GPU presentation. It is not a pure shaping time. Rust reached 110.9 ms p95 in another run after disabling the accessibility service. These observations do not identify a single cause. Do not infer an improvement from the older GPUI composer measurements, which used streaming load and a different display. The 50 ms comparison target is not consistently met.

TextEdit relays out a full document after a change. The current adapter does not virtualize rows. Develop provides monospace editing, and the project index exposes calls and source paths. The editor supports on-demand Rust navigation and bounded offline syntax colouring. Virtualized document layout and performance under load remain open.

### Input and accessibility

- Tested keyboard focus with Ctrl/Cmd+1 (Explorer filter), Ctrl/Cmd+2 (editor), Ctrl/Cmd+Shift+G (Graph), graph arrows, Home, Enter and editor undo. An editor arrow key left the graph selection unchanged. The dock menu also exposes these shortcuts. Reduce motion persists per project and removes egui transition and scroll animation.
- An egui input regression test feeds IME preedit and commit events into the document adapter. A candidate is displayed separately from canonical text. Only the committed character dirties the document. Native IME candidate window placement still needs device testing.
- AccessKit is enabled through bevy_egui and the Unix AT-SPI adapter. In an isolated D-Bus session, Orca listed QT and AT-SPI reported the focused editor by filename, its character count and content. This verifies discovery and the text bridge. It does not certify spoken navigation. The [Linux editor checks](#e549-logical-editor-text) below reproduce and correct the duplicated runs in the mixed-direction sample and verify the order of strings sent to Orca. Audible and visual directionality still require sign-off.
- A mixed English, Arabic, Hebrew, accented Latin and Japanese file exposed missing glyphs. Optional validated system fonts filled those gaps on Linux. Glyph availability depends on installed fonts. Mixed-direction caret movement, selection and round trips still need verification. Avoid assuming that shaping alone provides complete bidirectional editing.
- Tested 1× and 2× X11 scale factors on a 2640 × 1760 virtual screen. Moved and resized a window across two XRandR monitor regions. This does not reproduce a physical mixed-DPI monitor handoff. Native Windows, macOS and Wayland readers and displays remain release checks.

### Spatial view

`qt-runtime::workspace_graph` returns bounded nodes and directed edges from the index or a saved story notebook. A parent repository index is filtered to the open project before name resolution. The projection excludes remote SSH state. Both domains use the same `qt-app/src/graph.rs` view and `viewport.rs` renderer. Project-local state retains each domain's selection and pose while the dock is hidden. Refresh preserves selection by node ID when possible. An absent provider keeps its serialized tab identifier and position. No plugin code is executed.

The dock measures in logical points. The Bevy camera uses a private render layer and a texture scaled to physical pixels, capped at 4096 pixels on the longest side. Hit tests and labels use the same logical node rectangles. An ECS lifecycle test checks culling, 2× coordinates, resizing, a sleeping camera and release of sprites, camera, image and texture registration after hiding. A one-frame submission boundary separates egui input from rendering. The first target gets a warmup period and subsequent scene changes reactivate it.

Interactive checks covered independent North and South story notebooks with shared IDs, selecting a character at 2×, switching projects, returning to a dirty draft, restoring a missing tab and opening a Rust source from a three-node call graph. XDamage recorded 184 window changes in four seconds with a stationary graph and 201 with the graph hidden at 2×. These are whole-window damage notifications, not isolated GPU draws or wakeups. Camera suspension works, but the shell still redraws frequently. Profile idle power and repaint sources before setting a release budget.

### E5.2 scene viewport measurements

Timeline and Canvas share an immutable manuscript snapshot with the editor. Each visible view keeps a card index keyed by world coordinates. A replacement snapshot invalidates it, moving one card updates its bucket, and closing or hiding the view drops the index. Layouts over 512 scenes run on a shared worker with a four-job queue. Only the selection, camera and manual card placement are saved.

Run the CPU harness from the repository root with Rust 1.98.1. The recorded run used Linux x86-64 on an Intel Core Ultra 7 270K Plus. Only the app package was optimized in the development test profile. Debug information and incremental compilation were disabled.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p qt-app --locked --config 'profile.dev.package.qt-app.opt-level=3' \
  scene_viewport_benchmark -- --ignored --nocapture
```

Each synthetic chapter contains 100 scenes, two per day. One cold build includes placement, scene ID lookup and spatial indexing. Each subsequent 1280 × 720 query returns approximately 64–68 visible cards. The harness discards five warmups, checks each answer against an exhaustive intersection scan of the same precomputed positions, then reports nearest-rank p95 over 100 queries.

| View | Scenes | Cold build (ms) | Indexed p95 (µs) | Scan p95 (µs) |
| --- | ---: | ---: | ---: | ---: |
| Timeline | 1,000 | 0.183 | 1.228 | 0.976 |
| Canvas | 1,000 | 0.120 | 1.102 | 0.908 |
| Timeline | 10,000 | 2.180 | 1.178 | 5.137 |
| Canvas | 10,000 | 1.545 | 1.167 | 4.941 |
| Timeline | 100,000 | 25.264 | 1.209 | 44.571 |
| Canvas | 100,000 | 19.736 | 1.253 | 46.274 |

The scan was slightly faster at 1,000 scenes. Indexing reduced query time at 10,000 and 100,000 scenes. The largest cold builds exceeded a 16.7 ms frame budget, supporting the decision to build them on a worker. These CPU measurements exclude file loading, input, text layout, rendering, GPU presentation and the cost of overlapping all cards in one place. They cannot establish an end-to-end frame rate.

## E5.6 Streaming editor latency

On Linux x86-64, an isolated 1320 × 880 Xvfb window ran the Write layout with
the default synchronized Vulkan presentation and a warmed 98,733-byte copy of
`workspace-engine-architecture-plugin-handover.md`. The development build
used `profile.dev.package.qt-app.opt-level=3`, no debug symbols and
`QT_EDITOR_TIMINGS=1`. A local OpenAI-compatible fixture sent one text delta
every 50 ms per stream. With two active threads in one project, one chat was
visible and one was in the background.

After Ctrl+Home, the harness inserted a letter and removed it with Backspace,
polling a 260 × 12 pixel strip away from the caret every 2 ms. Each condition
discarded two warmups and measured 20 insertions. All 44 edits per condition
painted, including deletions. The fixture matched the original byte for byte.

| Active streams | Median to paint (ms) | p95 (ms) | Maximum (ms) | Editor widget p95 (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 43.9 | 48.1 | 48.3 | 3.514 |
| 1 | 40.1 | 48.7 | 48.9 | 3.568 |
| 2 | 37.3 | 47.7 | 49.9 | 3.091 |

With both streams active, alternating between cached threads took 32.7 ms
median, 51.6 ms p95 and 52.0 ms maximum from click to selection indicator
paint over 20 switches after two warmups. This measures local selection only.
Full transcript readiness, project switching and physical display latency
remain unmeasured.

Typing stayed inside the historical 50 ms comparison but missed the proposed
25 ms gate in every condition. An unsynchronized presentation trial yielded
48.5, 45.7 and 46.1 ms p95 respectively. The app retains its default mode.
Profile scheduling and presentation alongside widget work before assigning
the delay to any one stage.

## E5.7 Startup and idle cost

On Linux x86-64, launched the locked debug desktop in a dedicated Xvfb
session with Vulkan, a private session bus, an empty home and one 14-byte
Markdown file. The window was 1320 × 880. From immediately before process
creation, poll a 32 × 25 region at (10, 11) on the root display every 2 ms
until more than 200 pixels show the mint QT badge. Close via WM_DELETE_WINDOW,
wait for process exit and leave a 250 ms gap before the next launch.

The first launch took 469.9 ms. Over the next 20 launches with the same
home and project, the median was 423.0 ms, nearest-rank p95 was 446.0 ms
and the maximum was 446.1 ms. These measurements include process startup and
first paint. They do not cover a cold filesystem cache, full project indexing,
time to first edit or physical display scanout.

On launch 21, wait three seconds after paint and sample process CPU time
and resident pages in Linux procfs for 15 seconds without input. The process
used 16.1% of one logical CPU. RSS went from 566.2 to 578.3 MiB, including
shared mappings. The window ran without a window manager. The system
restricted access to the energy counter, so idle watts remain unmeasured.

## E5.8 Cached project navigation

Two local projects were loaded in the same isolated 1320 × 880 Xvfb window.
The first editor had the entire story notebook selected. The second showed
Rust source. Capture a reference for a 200 × 13 pixel strip through the first
line of each editor, away from the caret. Alternate Alt+Right and Alt+Left,
polling every 2 ms until the destination strip matches exactly. Each run had
two warmups and 20 measured round trips. The timing starts at arrow press,
excluding a 35 ms Alt lead for held shortcuts. Quick shortcuts press and
release the whole chord immediately.

| Build and load | Chord | Median (ms) | p95 (ms) |
| --- | --- | ---: | ---: |
| Original development build | Held | 118.2 | 149.4 |
| Optimized app, quiet | Held | 40.6 | 49.1 |
| Optimized app, quiet | Quick | 49.9 | 105.8 |
| Optimized app, concurrent builds | Held | 46.7 | 108.8 |
| Optimized app, concurrent builds | Quick | 78.3 | 122.3 |

The original input adapter could lose Alt on quick releases and collapse
the selection. The updated adapter tracks Alt in input order, applies history
before drawing and requests three redraws during the shortcut. Both optimized
conditions used the E5.6 app profile. Every measured chord in those conditions
restored the expected text and selection. Build profile and background load
also varied, so the numbers do not isolate the effect of any one change.
The proposed 100 ms p95 target remains open.

## E5.9 Concurrent indexing and local inference

QT ran in Develop on an isolated 1320 × 880 Xvfb display with Vulkan, default presentation and `profile.dev.package.qt-app.opt-level=3`. The editor held a warmed 98,733-byte Markdown document. Assistant remained visible. The destination project had a Rust document open. Each workload ran in a separate local process alongside the desktop.

| Concurrent load | Typing median / p95 / max (ms) | Held Alt switch median / p95 / max (ms) | Quick Alt switch median / p95 / max (ms) |
| --- | --- | --- | --- |
| QT index, first scan | 41.0 / 48.1 / 48.5 | 43.0 / 51.5 / 52.7 | 38.0 / 49.5 / 50.8 |
| QT llama.cpp, CPU | 47.7 / 52.5 / 53.1 | 44.5 / 53.5 / 55.0 | 44.7 / 51.0 / 52.1 |

The index service ran with its default background pacing on 1,200 generated Rust files of 48 functions each. Generation 1 finished in 64 seconds. Compilation of the local inference fixture overlapped part of this run, so the index result represents mixed load. The separate inference run used SmolLM2-135M-Instruct Q4_K_M with four CPU threads, zero GPU layers, a 2,048-token context and a 128-token generation cap. It returned 57 nonempty responses over 31.54 seconds.

For each load, insert w at the start and remove it 22 times. Exclude two warmups and poll the first line every 2 ms. Then alternate between cached projects 40 times per shortcut style and compare a rendered strip with the destination reference. All 88 editor changes were logged and painted, the original Markdown bytes matched, neither editor reported an unsaved change, and all 160 switches matched the destination. These results cover contention between processes. They do not isolate same-process scheduling, GPU inference, physical display latency or energy use. Both typing results exceed the provisional 25 ms goal. The inference run also exceeds the historical 50 ms comparison.

## E5.10 Focused editor redraws

An instrumented Linux build recorded key arrival in Bevy's First schedule and
the end of Last. The X11 harness recorded key injection and first changed
pixels. These stages include scheduling, renderer waits and display access.
The final interval is not a GPU execution timer. Each variant used 20
insertions after two warmups on the E5.9 document with no active streams.

| Variant | Median input to First (ms) | Median First to Last (ms) | Median Last to paint (ms) | End-to-end median / p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| Original | 3.9 | 5.3 | 26.2 | 36.2 / 48.4 |
| Disable MSAA | 9.3 | 5.6 | 26.7 | 40.6 / 47.9 |
| One queued frame requested | 7.9 | 5.5 | 26.7 | 39.3 / 48.2 |
| Serial rendering | 14.8 | 5.3 | 15.3 | 34.7 / 44.5 |
| Serial, one queued frame, MSAA off | 15.9 | 5.1 | 15.1 | 35.4 / 40.7 |
| Steady caret | 0.4 | 6.6 | 16.2 | 23.5 / 37.2 |
| Steady caret, serial | 0.5 | 5.9 | 15.9 | 22.6 / 28.3 |
| Steady caret, unsynchronized | 0.4 | 6.3 | 16.6 | 23.3 / 37.7 |

Independent medians need not sum. Tracing identified egui's cursor paint
timer as the dominant idle repaint cause. In bevy_egui 0.43.1 a pending
delayed repaint qualifies for immediate redraw. A focused idle editor kept
submitting the entire window. QT now defaults to a steady caret and retains
the existing renderer, presentation and antialiasing settings.

With the document focused and no input, sampled process CPU and 20 readings
of NVIDIA board power at roughly half-second intervals after three seconds
of settling. The two diagnostic builds used 127.0% and 22.4% of one logical
CPU respectively with blinking and steady cursors. Board power averaged
52.29 W and 51.01 W on a GeForce RTX 5080. The graphics board is shared
with unrelated processes. These are whole-board observations with tracing
enabled, not attributable app energy or system idle watts. The Intel Vulkan
adapter failed to select a presentation mode on this Xvfb surface, so no
integrated-GPU timing is available.

Repeated E5.9 without tracing on the updated build. The first index generation
covered 1,200 Rust files plus the prior compile database in 64.23 seconds.
No background build overlapped this repeat. The inference worker returned 55
nonempty responses in 29.79 seconds. All 88 editor changes were observed,
all 160 switches matched their destination, and the Markdown bytes matched.

| Concurrent load | Typing median / p95 / max (ms) | Held Alt switch median / p95 / max (ms) | Quick Alt switch median / p95 / max (ms) |
| --- | --- | --- | --- |
| QT index | 23.4 / 33.0 / 35.2 | 37.4 / 48.4 / 48.6 | 35.0 / 42.3 / 98.1 |
| QT llama.cpp, CPU | 26.6 / 37.9 / 40.2 | 43.1 / 56.3 / 81.4 | 33.5 / 42.6 / 50.3 |

## E5.11 Graph frame cadence

On the same isolated Xvfb desktop, dock the story graph in Develop, select
Sky and display two manually positioned cards at logarithmic zoom 0.25.
Move the pointer back and forth 60 pixels over empty canvas at 120 input
events per second for six seconds, holding the primary button. Then alternate
two wheel-down and two wheel-up events at 12 events per second for six
seconds. Sample separate horizontal strips across the Bevy grid and the
egui card edge at approximately 2 ms intervals. Exclude the first and last
half-second. Times describe changes in sampled content, including rounding
and readback jitter. They do not count physical display refreshes.

| Gesture and sampled region | Changes per second | Median interval (ms) | p95 (ms) | Max (ms) |
| --- | ---: | ---: | ---: | ---: |
| Pan, grid | 61.0 | 16.1 | 18.0 | 33.6 |
| Pan, card | 61.0 | 16.0 | 17.8 | 34.0 |
| Zoom, grid | 56.4 | 17.6 | 19.7 | 35.5 |
| Zoom, card | 56.4 | 17.6 | 19.7 | 35.5 |

Previously the same gestures produced a six-pixel horizontal drift. The
drag now accounts for motion between button-down and recognition of the drag.
Grid submission runs after the final egui pass and before Bevy camera and
transform updates. After the combined gestures the saved offsets differed
by less than 0.001 pixel, selection and both card positions matched exactly.
Moving the selected group 60 pixels right and 40 down shifted both cards by
the same amount. Reversing the move recovered both positions to within 0.001
world unit. Hiding, closing and reopening Graph preserved the selection.
This small graph still misses a consistent 16.7 ms frame budget.

## E5.15–17 Graph layout, geometry and persistence

Repeat the E5.11 gestures in the same dock. Count changes to the layout file's
modification time during zoom. Across these runs, 349 observed updates fell to
22–23 in six seconds. A keyboard or scroll event starts a 250 ms window for
that project. The next poll after the deadline includes hidden projects.
Pointer release and normal shutdown save immediately. The layout cache stays
in memory and tracks source identity, panel size and edits to placement.

Auto-arrange moved the two manually placed cards into one column. Undo
restored their positions. Selecting Astra by keyboard and switching projects
within the save window persisted the new ID and camera, both visible on return.
A separate regression check reorders the graph, inserts a node, resizes the
pane and reloads the saved view with the pinned position intact.

For the dense fixture, use 80 characters in ten rows of eight with links to
indices +8 and +17 modulo 80. Sample the grid and the card/wire strip as in
E5.11. The table gives visible changes per second on the latter strip, with
p95 inter-change time in milliseconds in parentheses.

| Dense graph | Pan | Zoom |
| --- | ---: | ---: |
| Cached layout, sprite segments | 48.4 (22.6) | 45.8 (23.6) |
| Batched mesh | 55.4 (19.8) | 55.2 (19.6) |
| Batched mesh, repeat | 56.0 (19.6) | 38.2 (44.2) |
| Mesh with adaptive wires | 55.4 (20.0) | 55.4 (21.3) |
| Mesh with adaptive wires, repeat | 57.0 (19.4) | 57.8 (18.4) |

One indexed mesh per visible target replaces per-segment entity updates.
Cubic wires use the screen-space curvature bound with a ceiling of 16
segments. A diagonal stroke at 2× scale preserved both endpoints and its
six-pixel width. Inspected both graph sizes for grid, wires where present,
card positioning and selection. The variable zoom results preclude attributing
a specific gain to adaptive subdivision. Neither run sustained the 60 Hz goal.

## E5.18 Script and provider boundaries

Run `bash sdk/measure-boundaries.sh` on Linux with a C compiler and the
`wasm32-unknown-unknown` Rust target installed. It builds and runs the
repository's own C and Wasm examples. Use only a trusted checkout.
This run used Linux x86-64, Intel Core Ultra 7 270K Plus, Rust 1.98.1,
Rhai 1.27.0 and Wasmtime 38.0.4. Development and test debug information
and incremental builds were disabled. Dependencies used optimization level 2.
Each row has 31 samples, the middle sample and nearest-rank p95 in
microseconds. Throughput divides sample count by total timed duration.

| Operation | Median µs | p95 µs | Calls/s |
| --- | ---: | ---: | ---: |
| Development, no import, cold AST | 232.07 | 261.99 | 4,009 |
| Development, cached AST | 214.82 | 221.38 | 4,634 |
| Novelist, one import, cold AST | 254.94 | 277.10 | 3,812 |
| Novelist, cached AST | 232.38 | 243.69 | 4,256 |
| Rhai, one coordinate pair | 163.02 | 176.97 | 6,049 |
| Rust, one pair | 0.82 | 1.07 | 1,094,401 |
| Rhai, batch of 80 | 257.41 | 268.48 | 3,866 |
| Rust, batch of 80 | 16.10 | 18.13 | 61,199 |
| Native verify, load and create | 72.26 | 84.59 | 13,668 |
| Wasm engine and compilation | 144,412.29 | 145,886.00 | 7 |
| Wasm linking, fresh store and initialization | 139.80 | 154.58 | 7,054 |
| Native warm, 32 B | 5.47 | 5.90 | 182,726 |
| Native warm, 4,096 B | 15.10 | 19.54 | 62,954 |
| Wasm warm, 32 B | 10.57 | 11.40 | 93,769 |
| Wasm warm, 4,096 B | 54.52 | 62.09 | 17,865 |

Registration uses a new lock key per pair and verifies both cache outcomes
and equal registrations. Each invocation still constructs a constrained
engine and evaluates imports. Script and Rust handlers both produce
`[id, x]` pairs and serialize for the response size check. A trial with 80
two-field maps exceeded the Rhai map budget. The pair representation fits
without relaxing the sandbox. The measured cost supports one batch per
event with drawing in Rust.

Each provider iteration loads the planar arm C example and compiles a fresh
component. After an untimed call on each, both receive the same compact JSON
and a variant padded before the first numeric field to the C fixture's limit.
All replies must give (5, 0). These are transfer **plus** parsing and compute
costs. The normal package manager canonicalizes input, so only this direct
test can retain the padding. Reuse of a live component is confined to this
test. Each production invocation retains its own engine, store and watchdog.
These measurements exclude process launch, transport, disk inventory and
journaling. Use `sdk/measure-providers.py` for the separate CLI comparison.
Compilation dominates this example. A change to production reuse would
require independent verification of cancellation and principal isolation.

## E5.19 Layout write recovery

Only successful atomic replacements count as saved. On failure, the
owning project retries its latest layout after two seconds, including
while hidden. Shutdown enqueues every final snapshot before joining the
writer. The writer acknowledges recovery so the desktop can clear the
matching error without dismissing an unrelated notification.

## E5.20 Provider memory

On the same machine, `python3 sdk/measure-providers.py --rss` validated the
49-byte arm request and 17-byte response on every call. The timing and GNU
time probes are separate. There were 30 fresh processes per measured row
after a first invocation per backend. GNU time reports the largest individual
resident high-water mark including waited-for children. Simultaneous RSS
across the CLI, script worker and component worker can exceed that value.

| Backend | First ms | Median / p95 ms | Peak RSS median / p95 KiB |
| --- | ---: | ---: | ---: |
| Wasm | 180.19 | 200.35 / 286.93 | 45,824 / 46,816 |
| Trusted native | 39.95 | 42.92 / 49.47 | 34,774 / 35,432 |

## E5.21 Cached Activity preview

Use the same 98,733-byte Markdown file and isolated Develop layout as
E5.10. Click the interrupted review link in the status bar. Poll a 140 × 16
pixel strip across the project name every 2 ms. Record the first changed
sample and the first exact match to the fully visible title. Click the window
close control and wait for the original strip. Check a 480 × 270 strip of the
editor after each change. Discard two warmups and measure 20 pairs per run.
The reported times start with button press and exclude pointer travel.

| Preview and load | First change median / p95 ms | Full title median / p95 ms | Close median / p95 ms |
| --- | ---: | ---: | ---: |
| Fade, concurrent build | 100.7 / 180.3 | 292.7 / 387.1 | 177.0 / 254.4 |
| Immediate, concurrent build | 71.1 / 187.4 | 71.1 / 187.4 | 115.8 / 214.6 |
| Immediate, after build | 32.1 / 38.5 | 32.1 / 38.5 | 50.0 / 59.0 |
| Fade, after build | 33.5 / 44.0 | 218.7 / 236.6 | 50.3 / 58.6 |

All four runs matched the original editor strip after every open and close.
The immediate preview reached the final title on the first changed sample.
The concurrent builds were uncontrolled and differed between runs. Their
first feedback exceeded 100 ms p95 in both cases. This measures the cached
interrupted-review preview, excluding remote transcript loading and decisions.

## E5.22–24 and spatial workspace verification

The Activity shortcut cycles project-qualified targets. The default is F4,
with Shift to reverse. Escape returns focus to the invoking control. Panels
offers F2, F3, F4 or Off per project. Jump and Review wait for the requested
project and session to load before focusing the destination. An isolated
Linux AT-SPI run with Orca, Speech Dispatcher and eSpeak NG generated speech
for the previews and review target with output routed to a null device.
A physical listening test and native desktop coverage remain outstanding.

See [S1–S9](../PLAN.md#spatial-workspace--composable-environments-and-semantic-zoom)
for the isolated editor, inspector, Combined layout and map checks. Bevy renders the Portfolio grid and region plates, graph surfaces and local arm preview to separate textures. egui overlays Portfolio labels, detail links and interaction controls. The shell gathers visible render requests on each frame
and selects the shortest reactive wake interval. Winit can wake sooner for
input, and presentation may be slower. Requested rates are scheduling hints.

## E5.27 Portfolio picking and idle measurements

On Linux with Vulkan and a private 1320 × 880 Xvfb window, open five saved
projects in Portfolio, center project-first at 215% and wait for animation
to finish. Drag on the gutter at (270, 260) back and forth by 120 logical
pixels once per second. Send 120 positions per second for six seconds.
Sample two native pixel strips at the same rate, one across empty grid at
(316, 205, 480, 30), one across the project heading at (323, 248, 300, 23).
Both changed 346 times in 720 samples, or 57.7 changes/s. Both median
intervals were 16.7 ms, p95 was 25 ms and the longest interval was 41.7 ms.
Intervals are quantized to the 8.33 ms sampling period. This measures
visible changes only. It does not establish 120 FPS delivery or physical
scanout timing. The final camera offset of −0.93 world units at 215%
matches the last pointer position two pixels from the starting point.

After the pan, allow three seconds to settle and sample Linux procfs CPU
time and resident pages for 10 seconds. Collect whole-window XDamage
notifications over the first four seconds and 21 NVIDIA board readings
at 500 ms intervals. Repeat on List after hiding Map.

| Surface | One logical CPU | Resident MiB, start / end | Damage events in 4 s | Whole board W, mean (range) |
| --- | ---: | ---: | ---: | ---: |
| Map | 28.1% | 606.5 / 606.5 | 76 | 35.21 (34.12–37.27) |
| List | 36.3% | 591.3 / 591.3 | 76 | 67.75 (35.33–123.80) |

The RTX 5080 was shared with other workloads. The large variation precludes
attributing the difference in power to either surface. Damage events cover
the whole window. The Bevy test separately checks that the world camera
sleeps after warmup, wakes on pan and releases its render resources when
hidden. The remaining shell redraw cost, physical display cadence and
battery consumption need independent measurements.

## E5.28 Reactive worker delivery

The desktop now polls the original async-channel receivers as streams with
a shared Rust waker. When a receiver becomes ready, one bounded notification
slot wakes the Winit event loop through its proxy. The first notification can
go immediately. The Tokio task waits 1/30 second before sending another, and
a notification arriving during that wait retains the trailing update.
Only the wake signal coalesces. File results and conversation messages stay
in their original queues, with one consumer and their original ordering.

Direct input still reaches Winit independently. Focused editing keeps a
100 ms fallback for two seconds following input, then returns to 500 ms.
Unfocused windows use a 500 ms fallback. Visible camera and simulation
requests override the focused interval. Subagents and work without an
attached stream can request 30 Hz polling. External file checks and the
cross-process Activity store still run periodically. Several specialist
panels, including package inspection and manual reports, still check
their own result channels on the next UI pass.

### Linux measurements

Repeated the E5.27 Xvfb procedure with the same project fixture, five
projects, 215% map scale and 1320 × 880 window. Results are individual
runs of an unoptimized Linux build. Tests and other workloads on the host
can affect CPU and GPU readings.

| Configuration | Surface | Process CPU, one logical core | XDamage events in 4 s | Resident MiB, start / end | Whole board W, mean (range) |
| --- | --- | ---: | ---: | ---: | ---: |
| E5.27 | Map | 28.1% | 76 | 606.5 / 606.5 | 35.21 (34.12–37.27) |
| Worker notifications, prior timer | Map | 24.7% | 78 | 576.9 / 576.9 | 36.02 (35.03–37.12) |
| Worker notifications and adaptive fallback | Map | 8.1% | 27 | 587.1 / 587.1 | 36.43 (34.87–37.72) |
| E5.27 | List | 36.3% | 76 | 591.3 / 591.3 | 67.75 (35.33–123.80) |
| Worker notifications and adaptive fallback | List | 12.6% | 32 | 579.4 / 579.4 | 36.52 (35.44–38.37) |

The six-second pan yielded 356 changes on both strips, or 59.3 changes/s.
The median and p95 intervals were 16.7 ms, with a 33.3 ms maximum. The
120 Hz sampler limits time resolution. These observations do not establish
sustained 60 Hz delivery, physical input latency, or attributable power use.

A loopback provider held a reply for four seconds, then emitted 80 numbered
parts at 25 ms intervals. Sampled the Assistant content rectangle
(1008, 455, 276, 202) on the second request at roughly 3 ms intervals.
No pixels in that strip changed during the last 1.5 s of the wait. The
first observed change followed the first recorded send by 58.8 ms. The
strip changed 43 times during the stream. This is one observation, not p95.
During the fourth request, switched to project-second and saved Markdown
while project-first was receiving part 34. Its original session contained
all four numbered sequences in order. Returning to Portfolio showed Done
for project-first and retained project-second as current. Restoring the
Markdown fixture externally refreshed the clean editor without input.

## E5.32–33 Portfolio motion and dense minimaps

Run the [Linux Portfolio probe](../sdk/measure-portfolio.py) with a local QT binary. It uses Python 3, Xvfb with `-displayfd` and `-fakescreenfps`, xwininfo, libX11, libXtst and a Vulkan-capable display stack. The optional `--screenshots` argument requires ImageMagick and a new output directory. Each trial creates its own display, temporary HOME and synthetic project catalog. All test input goes to the new server.

```sh
cargo build --locked -p qt-app
python3 sdk/measure-portfolio.py target/debug/qt --trace
python3 sdk/measure-portfolio.py target/debug/qt --trace --projects 1000 --hz 120
```

The probe opens Portfolio at 215% in a 1320 × 880 window. After settling, it measures process CPU over four seconds as a percentage of one logical core. It sends 120 pointer positions per second for six seconds along a repeating 120-pixel horizontal path. A single X11 image read at 240 Hz covers a grid strip and the project heading. A brightness mask excludes dark project geometry from the heading sample. The change interval uses the actual observation times, with roughly 4.17 ms sampling granularity. An unpaired sample means only one strip changed. Equal change times alone cannot establish matching world coordinates.

After release, both strips must match their starting pixels, the saved camera must return to the origin at the same zoom and a minimap click must move the saved camera southeast. The tool records JSON lines for each display setting. Run without `--trace` for an uninstrumented comparison.

With `--trace`, the probe enables `QT_FRAME_TIMINGS` for its child. Each diagnostic line reports requested Hz, elapsed microseconds between consecutive First probes and elapsed microseconds from First to Last. Statistics include only 120 Hz requests logged during the gesture, excluding the first interval after idle. First and Last are approximate schedule boundaries. These timings exclude parts of the render pipeline, window scheduling and physical presentation. In particular, configuring an Xvfb rate does not prove the Vulkan surface observes that refresh rate.

### Linux results

Same Linux development build configuration, Vulkan and isolated Xvfb. Each row represents one six-second run with 1,440 samples. The 1,000-project workload keeps the same five central projects and places the other 995 in rows below them. This measures navigation in a large catalog, with only nearby project cards and the minimap visible. It does not measure rendering 1,000 full-size cards.

| Projects | Minimap | Xvfb setting | Main probes median / p95 (ms) | Frame start median / p95 (ms) | Visible changes/s | Visible p95 (ms) | Idle CPU |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | Rounded | 60 | 1.80 / 2.50 | 16.73 / 17.86 | 57.67 | 20.92 | 5.7% |
| 5 | Rounded | 120 | 1.77 / 2.52 | 16.64 / 18.16 | 57.83 | 20.79 | 12.0% |
| 1,000 | Original | 120 | 3.45 / 4.26 | 16.96 / 18.30 | 56.67 | 20.93 | 12.0% |
| 1,000 | Batched | 120 | 3.18 / 3.93 | 16.69 / 18.14 | 57.67 | 20.90 | 6.2% |
| 1,000 | Batched repeat | 120 | 3.15 / 3.91 | 16.73 / 17.94 | 58.17 | 20.96 | 10.5% |

The two strips changed on the same samples throughout and returned to their original pixels. The camera returned to (0, 0) at 215%. The final probe also confirmed that a minimap click moved the camera without changing zoom for both sizes. The five-project minimap crop was pixel-identical before and after batching. Short idle readings varied, so these data do not establish an idle-power improvement.

![Original dense minimap on the left and pixel-aligned batched markers on the right, enlarged three times](workspace-examples/portfolio-minimap-batch.png)

Markers up to six logical pixels across now share one egui mesh. Pixel alignment keeps small markers visible and separates rows. The two batched runs reduced the measured p95 main schedule cost by 0.33–0.35 ms relative to the original sample. The frame-start interval remained close to 16.7 ms. A separate uninstrumented experiment with AutoNoVsync yielded 57.67 and 57.83 changes/s at the 60 and 120 settings with five projects. QT retains its standard presentation mode. The results do not identify the limiting component or verify sustained 60 or 120 Hz on a physical display.

## E5.34 Release editor under combined load

The [editor harness](../sdk/measure-editor.py) launches a locked release build
in a temporary HOME with a private Xvfb display, Vulkan, two generated
projects and the Develop layout. The [load example](../crates/qt-app/examples/editor_load.rs)
runs QT's indexer and CPU llama.cpp provider in separate local processes.
The assistant streams come from two threads connected to an ephemeral loopback
server. The model output does not drive either stream.

Run from the repository root with Python 3.10+, Xvfb, xwininfo, libX11,
libXtst, a Vulkan adapter, the native llama backend and an existing local
GGUF. Use separate runs for the two display settings.

```sh
cargo build --release --locked -p qt-app
cargo build --release --locked -p qt-app --example editor_load
for hz in 60 120; do
  python3 sdk/measure-editor.py target/release/qt --hz "$hz"
  python3 sdk/measure-editor.py target/release/qt --hz "$hz" --streams
  python3 sdk/measure-editor.py target/release/qt --hz "$hz" --streams \
    --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
done
```

The first project opens the 98,733-byte architecture handover as Markdown.
The second opens Rust. Calibrate distinct rendered strips for each document
and a one-letter insertion on the first line, away from the caret. Poll the
205 × 14 strip every 2 ms from XTest key injection to the first exact match.
Check the previous strip before every sample. Alternate insertion and
Backspace for 22 pairs, then Alt+Right and Alt+Left for 22 pairs.
Discard the first two pairs per operation. Record nearest-rank p95 and count
all changed editor events with `QT_EDITOR_TIMINGS=1`. Compare saved bytes
with the original. Timings include input dispatch, rendering and X11 sampling.
The editor widget measurement covers just the egui document field call.

For combined load, each stream emits a word every 50 ms. Check both stream
counts over the measurement window. Run SmolLM2-135M-Instruct Q4_K_M with a
2,048-token context, four CPU threads, zero GPU layers and up to 128 generated
tokens per request. Require completed generations during the run. Start a
fresh index of 1,200 Rust files with 48 functions per file. Check the scan is
still in flight after the last sample and wait for the reported file count.

### Linux release results

The host used an Intel Core Ultra 7 270K Plus. Each timing cell gives
median / p95 / maximum in milliseconds, with 20 insertions, 20 deletions
and 40 switches per row after warmup.

| Xvfb setting | Load | Insert | Delete | Cached switch | Editor field |
| --- | --- | --- | --- | --- | --- |
| 60 Hz | Baseline | 22.96 / 37.73 / 41.02 | 23.22 / 36.55 / 37.59 | 29.27 / 38.16 / 46.03 | 2.36 / 3.10 / 3.45 |
| 60 Hz | Streams only | 32.70 / 38.59 / 39.73 | 29.42 / 44.66 / 47.71 | 34.18 / 46.25 / 48.60 | 2.63 / 2.92 / 3.02 |
| 60 Hz | Combined | 36.12 / 50.91 / 54.63 | 36.91 / 47.56 / 54.47 | 37.81 / 49.58 / 52.28 | 3.20 / 3.62 / 3.63 |
| 120 Hz | Baseline | 23.08 / 35.25 / 35.36 | 23.42 / 38.17 / 38.26 | 30.00 / 39.73 / 42.64 | 2.96 / 3.08 / 3.19 |
| 120 Hz | Streams only | 34.36 / 46.64 / 49.08 | 33.15 / 37.61 / 39.45 | 32.85 / 42.33 / 44.52 | 2.49 / 3.00 / 3.47 |
| 120 Hz | Combined | 37.05 / 49.57 / 55.61 | 36.72 / 52.58 / 53.68 | 37.12 / 51.25 / 52.59 | 3.13 / 3.65 / 3.67 |

Including warmups, all 264 edits and 264 switches matched the expected
pixels. All six files matched their starting bytes after Ctrl+S. This early
check could miss an ineffective save. See E5.37 for the stronger check. In the E5.35
stream-only control each stream delivered 287 deltas over 14.40 s and
14.41 s respectively at 60 and 120 Hz. Under combined load the streams
delivered 293 and 294 deltas over 14.74 s at 60 Hz and 295 each over 14.80 s
at 120 Hz. Each combined run recorded 30 generations and finished indexing
all 1,200 files after sampling.

Cached switches met the proposed 100 ms p95 goal locally. Typing exceeded
25 ms even at baseline. The two streams alone raised median insertion
by 9.74 ms at 60 Hz and 11.28 ms at 120 Hz relative to baseline.
These single runs cannot isolate the cost of either worker. Loaded insertion at 60 Hz and deletion at 120 Hz
also exceeded the historical 50 ms comparison. The field call took under
4 ms at p95. Separate event dispatch, render queue and presentation timing
before attributing the remaining delay to any one stage. Xvfb configuration
does not establish physical display latency. Packaged builds, physical
displays, other platforms and contention inside a single process remain
unverified.

## E5.36 Conversation wakeups during typing

For 400 ms after a document change, while the focused window is on the
interactive timer, QT drains attached assistant streams on every frame and
uses the existing 100 ms Winit fallback for the tail. Other result channels
keep the ordinary worker waker. The next poll after quiet or blur reinstalls
that waker on each stream, including empty ones. A channel test exercises
this transition with queued fragments followed by a close with no more data.
The fallback is a scheduling interval. Rendering and OS delays can add time.

In paired 60 Hz Xvfb release runs with two streams and frame tracing enabled,
the original build ran 52.88 main schedules/s during typing and the revised
build ran 35.97. The probe counted First-to-Last samples over the full typing window,
including the 44 edits, warmup included, and intervening frames. This measures main
schedule frequency independently of physical display refresh.

| Build | Insert median / p95 (ms) | Delete median / p95 (ms) | Cached switch p95 (ms) | Main schedule p95 (ms) |
| --- | --- | --- | --- | --- |
| Before | 30.55 / 37.23 | 33.34 / 40.77 | 45.27 | 6.11 |
| During typing | 23.09 / 32.96 | 23.44 / 38.23 | 43.99 | 6.49 |

Both runs used a held Control key for the untimed save. The persisted
assistant replies matched the complete streams in each run. The smaller
number of main schedules came with improved median typing latency. Neither
run met the 25 ms p95 target. These single runs cannot establish the size of
the improvement on other systems.

## E5.37 Quick Save and stream completion

The original E5.34 and E5.35 disk check compared the restored file with
its initial bytes. It could pass even when a same-frame Ctrl+S inserted an
extra character into the buffer. The revised probe inserts a new character
outside the timed samples, sends the whole shortcut in one XTest flush,
waits for the changed file on disk, then removes the character and requires
a second successful save. The original binary failed the first transition.

Use `--trace` with the E5.34 commands for schedule counts. With `--streams`
the probe also finishes both responses during a final unsaved edit, checks
the two full assistant messages in session history and verifies the editor
can remove that edit. This checks persistence and continued editing. It
does not measure the time until the final assistant text reaches the screen.

### Revised Linux release with tracing

Each row passed 44 edits and 44 cached switches including warmup, both
disk transitions, and the final edit around two completed streams. The
last column counts fragments in the two persisted replies, including
ones sent during preparation and save checks.

| Load | Main schedules/s during typing | Insert median / p95 (ms) | Delete median / p95 (ms) | Switch p95 (ms) | Reply lengths (fragments) |
| --- | ---: | --- | --- | ---: | --- |
| 60 Hz streams | 36.31 | 23.26 / 34.01 | 23.81 / 35.51 | 42.97 | 375, 404 |
| 120 Hz streams | 36.14 | 23.65 / 35.41 | 23.73 / 38.48 | 46.13 | 374, 404 |
| 60 Hz combined | 35.48 | 26.38 / 52.62 | 26.64 / 46.97 | 52.45 | 445, 474 |

The combined run recorded 29 generations, 289 deltas per stream in the
measurement window and 1,200 indexed files. Its insertion p95 still
exceeded both typing targets. The narrow schedule and field p95 values
(7.45 and 3.50 ms) leave dispatch and presentation as the next stages to
measure. The Linux run covers Ctrl+S. Native Command+S and international
keyboards still need platform verification.

## E5.39 Linux input and rendering stages

Run the E5.34 release pair at 60 Hz with `--streams --trace`. Repeat with
`--serial` and repeat both configurations with `--model` as in E5.34.
Use the same binary for all four runs. The isolated launcher requests
`QT_EDITOR_PHASES` alongside `QT_FRAME_TIMINGS` and `QT_EDITOR_TIMINGS`.
The serial diagnostic sets `QT_EDITOR_SERIAL_TRACE` to disable Bevy's
pipelined rendering plugin for that launch. Regular launches keep the
standard Bevy rendering path.

Python and Rust share Linux CLOCK_MONOTONIC. Each measured key press
carries its First and Last probe timestamps into the render world via
ExtractSchedule. Two more probes bracket Bevy's render_system, which
submits work and can call present. The app logs no characters, key codes,
paths or text. The harness requires one ordered sequence per timed edit,
including warmups, with render entry before the first matching editor strip.
It checks the number of changed widget calls independently. Do not compare
the press frames for project navigation, which can contain multiple key
events and intentionally queue extra frames.

| Interval | Boundaries |
| --- | --- |
| Dispatch | XTest injection to the First probe |
| Main | First to Last probes |
| Handoff | Last to extraction, including possible waits for a previous render |
| Prepare | Extraction to the probe before render_system, including surface acquisition |
| Render | CPU time across render_system and adjacent scheduling |
| Residual | Return probe to first matching X11 sample, signed because pixels can appear before return |

The measurements associate an input frame with the next observed change.
They cannot identify which swapchain image reached the display, especially
with pipelining. These are CPU and X11 observations, with no GPU timestamps
or physical display measurement. Each `at_p95` breakdown describes one
observed edit ranked by its total duration. Independent stage percentiles
do not add up to the end-to-end percentile.

### Four release runs

Each run matched 44 press frames, widget edits and changes to the sampled
strip, verified 44 switches, wrote and restored the changed document and
matched both complete assistant replies. Each combined run recorded 29
generations and completed its 1,200-file index after input sampling.

| Workload | Renderer | Insert median / p95 (ms) | Delete median / p95 (ms) | Switch p95 (ms) |
| --- | --- | --- | --- | ---: |
| Streams | Pipelined | 22.78 / 39.23 | 23.13 / 33.56 | 42.39 |
| Streams | Serial | 22.56 / 38.21 | 22.76 / 38.38 | 43.83 |
| Combined | Pipelined | 26.75 / 42.96 | 29.83 / 51.34 | 50.44 |
| Combined | Serial | 24.85 / 39.29 | 24.77 / 45.09 | 45.66 |

Stage breakdown of the p95 insertion for each run, in milliseconds.

| Workload | Renderer | Dispatch | Main | Handoff | Prepare | Render | Residual |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Streams | Pipelined | 5.21 | 4.72 | 13.48 | 1.50 | 15.09 | −0.77 |
| Streams | Serial | 0.31 | 5.71 | 0.39 | 1.91 | 29.77 | 0.13 |
| Combined | Pipelined | 0.34 | 5.95 | 0.24 | 2.31 | 38.05 | −3.94 |
| Combined | Serial | 16.64 | 7.06 | 0.06 | 0.73 | 16.11 | −1.31 |

Serial reduced the handoff delay but could stall input dispatch instead.
The serial combined p95 deletion spent 21.99 ms reaching First. The
corresponding pipelined deletion spent 16.31 ms reaching First and 12.20 ms
in handoff. Neither option met the 25 ms typing target. Keep pipelining
by default. Test presentation on physical displays before changing the
renderer for all cameras or other platforms.

## E5.40 Presentation requests under load

The Linux editor and Portfolio probes accept `--trace --present MODE`.
They check the request extracted for Bevy's primary window before
measuring. A binary missing the diagnostic fails this check. Normal
desktop launches retain Bevy's defaults. This experiment keeps pipelined
rendering enabled and uses one release binary for all rows.

| Mode | Request received by the render world |
| --- | --- |
| `fifo` | Default FIFO with no latency override |
| `fifo-one` | FIFO with desired maximum frame latency of one |
| `mailbox` | Prefer mailbox presentation |
| `auto` | AutoNoVsync, preferring immediate presentation |

The request alone cannot identify the surface mode. Bevy can fall back
to immediate presentation or FIFO for a mailbox request, and the driver
can clamp the latency hint. These Xvfb observations cannot establish
tearing, physical scanout timing or the benefits of mailbox on a monitor.

Build both artifacts as in E5.34. The following commands run one workload
per private display, with no overlap between trials.

```sh
for mode in fifo auto mailbox fifo-one; do
  python3 sdk/measure-editor.py target/release/qt --trace --present "$mode" --hz 60 --streams
done
for mode in fifo-one mailbox auto fifo; do
  python3 sdk/measure-editor.py target/release/qt --trace --present "$mode" --hz 60 --streams \
    --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
done
for mode in fifo auto mailbox fifo-one; do
  python3 sdk/measure-portfolio.py target/release/qt --trace --present "$mode" --projects 1000 --hz 120
done
```

### Editor measurements

Each row excludes two warmup pairs from 22 insert/delete pairs and
22 round trips between cached projects. Times are milliseconds from
injection to matching pixels in the editor strip. Each p95 uses the
nearest rank among 20 observations per edit direction or 40 switches.
The combined workloads use separate QT index and CPU inference processes
alongside the same two loopback streams.

| Load | Request | Insert median / p95 | Delete median / p95 | Switch median / p95 |
| --- | --- | ---: | ---: | ---: |
| Streams | FIFO | 23.69 / 36.28 | 23.35 / 36.00 | 33.48 / 42.69 |
| Streams | FIFO one | 23.65 / 35.76 | 23.22 / 34.10 | 31.43 / 42.87 |
| Streams | Mailbox | 23.78 / 37.10 | 23.82 / 40.14 | 32.96 / 40.95 |
| Streams | Auto | 23.61 / 37.39 | 23.41 / 38.21 | 32.96 / 45.64 |
| Combined | FIFO | 25.57 / 43.32 | 25.20 / 35.78 | 39.30 / 51.34 |
| Combined | FIFO one | 26.42 / 51.67 | 25.36 / 44.20 | 37.02 / 52.16 |
| Combined | Mailbox | 26.71 / 44.31 | 27.25 / 42.57 | 35.21 / 48.47 |
| Combined | Auto | 26.58 / 41.79 | 26.47 / 48.85 | 34.71 / 45.43 |

All eight completed runs matched the expected pixels for 352 edits and
352 switches including warmups. Each saved a changed document, restored
the original bytes with a second save and matched both complete streamed
replies. Each combined run recorded 28–29 generations during sampling and
completed its 1,200-file index afterwards. An interrupted FIFO combined
trial produced no result. The replacement used the same verified binaries.

Every cached switch p95 was below 100 ms. No configuration reached
25 ms p95 for typing. One run per combination gives limited evidence
for ranking small differences. The stream-only insertion p95 for handoff
alone ranged from 11.88 to 13.62 ms, and the render probe p95 spanned
15.19–15.85 ms. The automatic request did little to reduce those delays.
Keep FIFO for normal launches. Further work needs a physical presentation
trace and in-process workloads before setting a release threshold.

### Dense Portfolio measurements

The E5.32 gesture and sample strips ran against 1,000 projects at a
virtual 120 Hz. Each row uses 1,440 samples across six seconds of motion
after a four-second idle CPU measurement. CPU is relative to one logical
core. The two strips cover Bevy geometry and egui headings.

| Request | Changes/s per strip | Interval p95 (ms) | Main schedule p95 (ms) | Idle CPU (%) |
| --- | ---: | ---: | ---: | ---: |
| FIFO | 58.33 | 20.66 | 2.59 | 10.0 |
| FIFO one | 57.67 | 20.94 | 2.46 | 10.5 |
| Mailbox | 57.67 | 20.87 | 2.39 | 5.7 |
| Auto | 57.50 | 20.84 | 2.47 | 5.7 |

All four trials recorded zero late and zero unpaired samples, restored
the camera and both pixel strips, and moved the camera through the minimap.
The default request matched or exceeded the alternatives for visible
movement here. None demonstrated sustained 60 Hz or the requested
120 Hz. Short CPU observations cannot resolve idle power.

## E5.41 Docked simulation cadence

[The Kinematics probe](../sdk/measure-kinematics.py) uses the same isolated
Linux window and release build as E5.40. It opens **Panels → Kinematics**
in the Editor dock, plays the local two-link arm, chooses each rate,
switches to Editor while playing, returns to Kinematics and pauses.
The shared X11 helper waits until the window is viewable before focusing
it. This avoids a startup race where the title is already visible to
`xwininfo` but the X server rejects focus with `BadMatch`.

```sh
python3 sdk/measure-kinematics.py target/release/qt --hz 60
python3 sdk/measure-kinematics.py target/release/qt --hz 120
```

Each playing rate gets a 0.7 s settling period and six seconds of samples
at 240 Hz. The probe reads only a 120 × 120 pixel area at the shoulder,
away from controls, labels and the pointer. It checks every logged frame
request during each window. Visible updates count changes in the sampled
area. The reported p95 is the interval between changes. Measured cadence
can fall short even when the request and motion checks pass.

### Initial release observations

| Requested Hz | 60 Hz Xvfb changes/s | Interval p95 (ms) | 120 Hz Xvfb changes/s | Interval p95 (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 15 | 14.84 | 133.24 | 14.84 | 133.04 |
| 30 | 30.02 | 37.86 | 30.02 | 37.88 |
| 60 | 58.37 | 20.96 | 57.87 | 20.94 |
| 120 | 58.37 | 20.91 | 58.04 | 20.91 |

On both displays, the hidden and paused samples each showed three seconds
with no simulation requests and no changes in the crop. The host still
ran 6.34–6.68 main schedules/s. Returning to the tab restored the
120 Hz request and visible motion. The 15 Hz row exposed uneven spacing
despite its near-target average. Neither setting established physical
high-refresh presentation.

## E5.42 Low-rate simulation pacing

The arm rotates at 36 degrees/s. A wake just before the intended step
can leave the same pose visible for two intervals. To distinguish a
smoother cadence from faster playback, the probe also estimates angular
speed from the pale first link in the default dark theme. It finds the
centroid relative to the fixed shoulder every half second, unwraps the
angles and measures net rotation over elapsed time. It computes this
after capture. The 33–39 degrees/s check allows for discrete steps,
pixel alignment and the shorter two-second resume sample.

A repeat of the original build with speed checks enabled recorded
133.22 and 133.14 ms p95 at 15 Hz on the 60 and 120 Hz virtual displays.
Rounding to the nearest tick on the previous clock yielded 133.17 and
129.24 ms. It also increased the 30 Hz p95 from 49.95 and 37.98 ms to
54.04 and 66.68 ms. That variant was discarded.

Resetting the clock on rate changes and allowing a quarter-tick lead
with egui time still yielded 128.95 and 133.24 ms at 15 Hz. An interval
trace showed a 21 ms wake followed by 46 and 67 ms wakes, while visible
changes were spaced about 21, 46 and 129 ms apart. Bevy can take
`Time<Real>` from a previous render, and bevy_egui passes that time to
the UI. A simulation using that clock can account for a short interval
on a later frame.

The retained [arm update](../crates/qt-app/src/desktop/project/kinematics.rs)
samples monotonic time directly. It allows the next pose in the final
quarter of its interval and advances the clock by the scheduled duration,
preserving any lead. Changing the rate starts a new clock at the current
pose. Hiding or pausing discards the clock. Other views retain their
existing timing.

| Requested Hz | 60 Hz Xvfb changes/s | Interval p95 (ms) | 120 Hz Xvfb changes/s | Interval p95 (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 15 | 15.01 | 70.88 | 15.01 | 70.61 |
| 30 | 29.85 | 37.54 | 30.02 | 37.32 |
| 60 | 58.37 | 20.90 | 57.71 | 20.90 |
| 120 | 58.37 | 20.94 | 58.70 | 20.84 |

Both runs measured 36.16 degrees/s at 15 Hz. Across all eight rate
samples the estimate ranged from 35.52 to 36.18 degrees/s, with no
late captures. Both hidden and paused checks passed. Returning to the
tab restored motion at 58.12 and 59.11 changes/s respectively. These
runs support keeping the low-rate fix. High-refresh delivery remains open.

## E5.43 Primary window sampling

QT keeps Bevy’s default four samples for the main window camera. Bevy 0.20.1 allocates a
separate multisampled colour attachment when the camera has more than one
sample. The primary camera supplies a background for egui. The egui renderer
uses its own single-sample pipeline and tessellated edge coverage. Offscreen
Portfolio, graph and simulation cameras keep their existing settings.

The two Linux probes accept `--trace --window-samples 1` or
`--trace --window-samples 4`. They fail unless the render world reports
the requested sample count on a window camera. The editor probe also hashes
a 495 × 440 region of rendered Markdown outside the caret and chat.
Use the locked release commands in E5.34, then run each command on its
own private display.

```sh
for n in 4 1; do
  python3 sdk/measure-editor.py target/release/qt --trace --streams --window-samples "$n"
done
for n in 1 4; do
  python3 sdk/measure-editor.py target/release/qt --trace --streams --window-samples "$n" \
    --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
done
for n in 4 1; do
  python3 sdk/measure-portfolio.py target/release/qt --trace --projects 1000 --hz 120 \
    --window-samples "$n" --screenshots "target/portfolio-$n"
done
```

The default release profile used thin LTO and four code generation units.
All six runs used executable SHA-256 `e424c26f74730031b15906e7ed26d267b0a1bbc365da414959f5f764508cecaf`.
These are injection-to-pixel times in milliseconds at 60 Hz Xvfb. Combined
runs used separate indexing and local inference processes.

| Load | Samples | Insert median / p95 | Delete median / p95 | Switch median / p95 |
| --- | ---: | ---: | ---: | ---: |
| Two streams | 4 | 25.47 / 42.52 | 24.17 / 33.55 | 35.46 / 68.25 |
| Two streams | 1 | 23.63 / 40.21 | 24.10 / 42.11 | 34.08 / 46.35 |
| Combined | 1 | 27.49 / 53.92 | 26.87 / 50.15 | 38.81 / 58.78 |
| Combined | 4 | 25.56 / 72.30 | 31.22 / 41.30 | 36.53 / 52.94 |

The four editor runs shared one pixel hash (`998a6b153025…`), matched
176 edits and 176 switches, verified eight writes and recovered eight
complete streamed replies. The combined samples recorded 27 and 28
generations and both 1,200-file indexes completed. The two full Portfolio
screenshots were byte-identical. At 120 Hz Xvfb, one and four samples gave
56.50 and 58.17 visible changes/s respectively. Neither had unpaired grid
and heading observations. Both restored the camera and followed the
minimap click.

The single-sample experiment removes the additional colour attachment. These
measurements do not establish lower input latency or idle power. In
particular, the deletion p95 increased in both comparisons. As in E5.10,
the results do not justify changing the desktop default. All switch
p95s stayed under 100 ms. No typing p95 met 25 ms. This comparison
does not cover physical displays or other graphics backends.

## E5.44 In-process editing load

The [editor harness](../sdk/measure-editor.py) can run the index scan and
four-thread llama.cpp inference inside the desktop process. Build the
Linux-only probe explicitly. Use a normal release build for distribution.

```sh
cargo build --release --locked -p qt-app --features editor-load-probe --bin qt --example editor_load
python3 sdk/measure-editor.py target/release/qt --trace --streams --window-samples 1 \
  --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf --in-process
python3 sdk/measure-editor.py target/release/qt --trace --streams --window-samples 1 \
  --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
```

The harness checks the desktop PID before injecting input. It rejects an
ordinary release binary in the first command. The probe uses the first
project's runtime index manager for a third, disposable 1,200-file Rust
project. The runtime's llama backend loads the supplied model with zero
GPU layers, four inference and batch threads, a 2,048-token context and
a 128-token output limit. Both processes use the same generation request
implementation. The two streaming assistant replies still come from
the loopback server. Inference generates independent background work.

For the in-process run, QT reports the start and end of each generation
on the monotonic clock. At least one entire generation must fall within
each of typing and project switching. The index service must report an
active scan before the first edit and confirm it is still active on a
signal after the final switch, before completing its first generation.
The separate-process control retains E5.34's worker liveness and progress
checks. Its generation count includes quick-save verification. Do not
compare these two counts as inference throughput.

### Paired Linux observations

Two runs in each mode used a single locked feature build with the same
GGUF, 60 Hz Xvfb, Vulkan, FIFO and one window sample. The table follows
execution order. Each cell gives median / p95 in milliseconds.
[Per-run results and phase timings](workspace-examples/editor-load-measurements.json)
include the binary and model digests for the workload comparison.

| Work placement | Insert | Delete | Cached switch |
| --- | ---: | ---: | ---: |
| In process, first | 42.77 / 55.73 | 31.68 / 49.33 | 38.17 / 47.27 |
| Separate, first | 36.82 / 73.73 | 30.00 / 55.69 | 36.07 / 50.38 |
| Separate, repeat | 34.57 / 55.46 | 36.43 / 55.99 | 36.79 / 51.10 |
| In process, repeat | 26.41 / 48.31 | 28.22 / 42.18 | 36.37 / 51.07 |

All four scans completed with 1,200 files. All 176 observed edits, 176
switches, eight saved byte transitions and eight final replies matched.
The editor crop also matched E5.43. The first in-process run completed
12 generations wholly within typing and 12 within switching. The repeat
completed 11 and 12 respectively. The repeat added a stricter check
against individual key injection and visible-pixel timestamps. After
warmups, 40/40 edits and 35/40 switches fit entirely inside a recorded
generation. This conservative count omits intervals crossing generation
boundaries and any generation still underway at the end of sampling.
These intervals describe elapsed work and scan state, not CPU residency.

The cached-switch goal held. Typing p95 still exceeded 25 ms. The
in-process median insertion varied by over 16 ms between runs, so the
small sample does not support a reliable ranking by process placement.
Physical display timing, idle power and sustained high refresh remain
separate gates.

### Default sampling follow-up

A separate in-process run with `--window-samples 4` exercised the sample
count used in regular builds. It ran during unrelated disk activity,
including Cargo verification, so it is a functional check under load
and is excluded from the paired comparison. Insert, delete and switch
p95 were 51.46, 49.36 and 50.57 ms. All 44 edits, 44 switches, two saves,
two replies and 1,200 indexed files matched. Of the timed operations,
38/40 edits and 34/40 switches fell wholly within recorded generations.

The final normal release, built without the workload feature and with
no sampling override, reported four samples in the render world and
matched the editor crop. Eight additional edits and switches and both
save transitions verified. A separate `--in-process` invocation against
this build failed the required PID handshake before measuring input.
The Linux CI job checks the feature configuration in addition to the
ordinary workspace checks. It does not run the local GGUF benchmark.

### E5.45 Find in a long draft

In a focused document, use **Ctrl/Cmd+F** or **Find and replace**. Search is literal, case-sensitive and limited to the open buffer, including unsaved edits. **Enter** and **Shift+Enter** step forward and backward with wraparound. **Alt+Down** and **Alt+Up** step while Find is open. Choose a result to reveal it. **Escape** returns to the selection in the editor. **Replace** changes the selected match. **Replace all** affects the current document only. Save separately.

The editor snapshots the string for a background scan. One scan can be pending per open Find panel. A result must match the current query and process-local document revision, including after undo, a file switch or a reopen. Each hit stores byte and character offsets and a line number. The result list builds only visible rows and a small overscan. Match storage still scales with the number of hits. The undo checkpoint and snapshot copy still use the full text.

**Isolated Linux desktop verification.** Used an Xvfb development build with an ordinary 1,111,659-byte Markdown file containing 10,901 lines. Added an unsaved “beacon” at the start. A quick Ctrl+F found all four occurrences. Repeated Enter reached [line 4,901 after accented text and an emoji](workspace-examples/editor-find.png). Replaced one match with “lantern”, used Ctrl+Z and saved. The bytes matched the original plus the initial unsaved insertion. Shift+Enter and Escape returned to line 9. Typing “torch” replaced just that match and Save produced the expected bytes. Searching for [10,897 occurrences of “shoreline”](workspace-examples/editor-find-dense.png) and switching to a second document yielded zero matches there. The second file was byte-identical. A widget test also checks wraparound, reverse navigation, focus and a delayed reply after changing documents.

This verifies the virtualized search list. The main TextEdit still holds a whole-document galley. egui can cache paragraph layout, but main-editor row virtualization, language services and the 25 ms typing target remain open. These checks provide no new latency measurements.

### E5.46 Rust source navigation

The Bevy editor runs a short-lived local rust-analyzer on a blocking worker only following an explicit Definition or References command. Project trust matters because analyzer discovery can invoke Cargo. The worker receives up to 64 open Rust files totaling at most 16 MiB. It converts the editor's scalar offsets to UTF-16 and validates returned ranges before offering project-local Rust locations. Results never automatically take focus.

[References in an unsaved draft](workspace-examples/rust-references.png) shows the original call in `run`, the unsaved call in `probe` and the declaration in another file. The isolated Linux run used rust-analyzer 1.98.1 and a standalone two-file Cargo workspace. Changing `util.rs` after reviewing Definition refused the jump and left `lib.rs` active. Opening a reviewed target uses the normal editor file guard and a content digest. Open tabs use the existing document revisions. For unopened files the check during indexing uses filesystem modification time, which cannot detect a rewrite with a preserved or coarse timestamp. A multi-file request is not an atomic filesystem snapshot.

The current implementation keeps one return location. Each request starts a fresh process. This test does not establish large-workspace indexing latency, packaged analyzer availability, syntax highlighting or parity with the former symbol browser.

### E5.47 Offline source highlighting

Develop colours unsaved source in the host editor using the existing index grammars. Rust, C/C++, TypeScript, TSX, JavaScript and JSX share one set of syntax roles. JavaScript uses the TSX parser. These are syntactic hints. The independent Rust commands still use rust-analyzer on request.

Only one parse runs at a time per editor. The worker checks for cancellation and applies a cooperative 250 ms parse and traversal budget. The host uses plain editing while waiting, when a grammar is unavailable or when a snapshot exceeds 256 KiB or 16,384 spans. A document revision invalidates the old ranges even if TextEdit changes the text and lays it out again inside one pass. Write keeps its normal prose field.

The isolated Linux desktop showed [dark Rust source](workspace-examples/syntax-dark.png) and [the light theme after Back](workspace-examples/syntax-light.png). Changing 42 to 47, opening the definition of `beacon` in another file and returning preserved 47 while the file still contained 42. Clearing the highlighted TypeScript file and undoing restored its text and colours. A 281,178-byte Rust file accepted edits in plain mode. Unit coverage includes nested comments, raw strings, Unicode and incomplete TypeScript.

The initial implementation cached spans for one revision. [E5.55](#e555-return-to-highlighted-source) extends reuse to two live revisions. egui still constructs a styled layout job for the whole buffer, including on repaints. Retaining a galley across frames without tracking font atlas replacement risks invalid glyphs. Measure this cost under load alongside the virtualized alternative before deciding on a production editor. These checks cover Linux Xvfb and leave physical display and native input gates open.

### E5.48a Visible text meshes

The [experimental layouter](../crates/qt-app/src/files/viewport.rs) keeps the native TextEdit buffer, global selection, undo and input method handling. It groups 16 logical lines at a time and records exact offscreen glyph positions without retaining their drawable meshes. Warm frames submit blocks near the viewport to the current font atlas. A changed block is measured again. Width, scale, font, line height or document changes invalidate the metrics. The initial pass still shapes the full document. A line that wraps to hundreds of rows still belongs to a single block. Large selections and accessibility requests still visit offscreen glyphs.

The normal desktop omits the probe. To inspect the Linux desktop experiment, build with `--features editor-load-probe` and set `QT_EDITOR_VIEWPORT=1` for the isolated process. The original experiment covered documents up to 512 KiB with a 256 KiB source-colour budget. [E5.81](#e581-large-source-windows) extends the opt-in limits. The [in-process comparison](../crates/qt-app/src/files/viewport/tests.rs) runs independently of that environment setting.

```sh
cargo test --release --locked -p qt-app --features editor-load-probe --bin qt \
  'files::viewport::tests::compare_' -- --ignored --nocapture --test-threads=1
```

Both paths use the same document adapter, egui ScrollArea and TextEdit with a 660 × 480 logical point screen. The Rust fixture has 1,400 source lines and the prose fixture has 1,200 paragraphs. A separate control replaces the prose newlines with spaces. Source spans are prepared outside the timer. A mutation immediately invalidates the old colours inside the frame. The continuous case shifts valid spans before each successive leading space. The alternating case reuses the same two texts, so cache hits are expected. Scrolling sets a series of vertical offsets. Switching alternates the active TextEdit between two open buffers. These timings exclude parsing, disk access, Bevy scheduling, GPU submission and presentation. They cannot establish the end-to-end input target.

The comparison runs the default path, the experiment twice and the default again. Each pass discards four warmups and records 40 frames per typing or scroll case and 20 per switch direction. The tests compare the full text with the document after each frame.

**Interaction checks.** Automated comparisons covered Unicode, wrapping, paragraph boundaries, cursor positions, visible row meshes and offscreen AccessKit text. A whole-document selection across 230 lines survived IME preedit, replacement with 你 and undo. In isolated Xvfb the experimental editor opened 109,549 bytes of highlighted Rust, scrolled, used Find to reach the final function, navigated to a definition in another file and returned with Back. In Write, adding five bytes at the start of a 116,400-byte draft, saving, replacing the whole draft and undoing restored the expected 116,405 bytes on disk. See [the native XIM check](#e550-linux-input-methods) and [the Orca check](#e551-spoken-editor-navigation) for later Linux coverage. Physical display latency and cross-platform sign-off remain open.

**Optimized widget comparison.** Each cell shows p95 milliseconds for the two runs. [Raw frame measurements](workspace-examples/editor-viewport.json) include median times. The alternating case is labelled typing.

| Fixture and operation | Default | Viewport |
|---|---:|---:|
| lib.rs continuous | 2.252 / 2.091 | 0.179 / 0.187 |
| lib.rs scroll | 0.910 / 1.577 | 0.519 / 0.528 |
| lib.rs switch | 22.253 / 21.900 | 23.964 / 23.769 |
| lib.rs typing | 21.761 / 21.028 | 0.774 / 0.780 |
| notes.md continuous | 0.254 / 0.250 | 0.124 / 0.125 |
| notes.md scroll | 0.021 / 0.021 | 0.355 / 0.356 |
| notes.md switch | 13.017 / 12.795 | 14.493 / 14.227 |
| notes.md typing | 0.038 / 0.039 | 0.094 / 0.095 |
| single.md continuous | 12.190 / 12.012 | 14.196 / 13.576 |

### E5.48b Desktop comparison

The [Linux release samples](workspace-examples/editor-viewport-desktop.json) used the same executable, 60 Hz Xvfb, Vulkan, one window sample and the existing 98,733-byte Markdown workload. Compare `python3 sdk/measure-editor.py target/release/qt --trace --window-samples 1 --hz 60` with and without `--viewport`. For the two loaded runs add `--streams --in-process --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf`. Both included two complete assistant streams, 1,200 indexed files and CPU inference overlapping measured edits and switches. The first three timing columns are visible p95 milliseconds. The last measures only the synchronous editor call.

| Run | Insert | Delete | Switch project | Widget |
|---|---:|---:|---:|---:|
| base | 40.05 | 39.77 | 39.26 | 3.67 |
| probe | 42.11 | 46.89 | 89.53 | 3.06 |
| probe-load | 46.19 | 43.71 | 96.55 | 3.26 |
| base-load | 42.29 | 46.88 | 47.71 | 3.73 |

Across four runs the same pixels returned for all 176 edit transitions and 176 project switches. Eight save transitions matched exactly. The first pilot exposed a stale first-line sampling coordinate after the Find bar moved the source. The updated harness checks insertion, restoration and saved bytes before accepting a run.

**Decision.** Retain the production TextEdit. Continuous Rust typing was faster in the widget, but the desktop Markdown comparison did not bring visible typing under 25 ms. Loaded project switching rose from 47.71 to 96.55 ms p95. Rebuilding geometry on re-entry and the single-paragraph regression warrant further work. A full visible-row implementation should retain bounded metrics per document and avoid allocating glyphs for offscreen rows. These Linux measurements do not qualify a replacement or establish packaged performance on other platforms.

### E5.48c Returning to a document

The optional viewport now retains stripped geometry for the two most recently used eligible document sessions in each project editor. The full text of each block still has to match. Width, scale, font or line-height changes clear the session's measurements. The active-tab close action releases that entry. Text with fewer than 16 newlines uses the ordinary editor because a single block would need a full mesh anyway. The 512 KiB limit per document remains. Peak memory for two sessions has not been qualified.

The [optimized widget measurements](workspace-examples/editor-viewport-return.json) use the E5.48a command and fixtures. Each pair gives the two p95 measurements in milliseconds. These were collected after the other QT builds finished.

| Operation | Default | Experimental |
|---|---:|---:|
| Return to Rust | 21.526 / 21.131 | 0.744 / 0.733 |
| Return to Markdown | 12.729 / 12.536 | 0.526 / 0.523 |
| Continuous Rust edits | 1.975 / 1.978 | 0.187 / 0.181 |
| Continuous Markdown edits | 0.224 / 0.222 | 0.121 / 0.121 |
| Single-paragraph edits | 10.812 / 10.815 | 10.754 / 10.725 |
| Scroll Markdown | 0.022 / 0.023 | 0.343 / 0.338 |

The alternating widget benchmark returns to open buffers in one editor. The desktop benchmark switches projects, each with a separate editor. Retaining two entries directly benefits the former. A project switch also includes activation, scheduling, painting and presentation. A separate regression edits an offscreen paragraph with Unicode while another document is active, then compares row counts and cursor positions with TextEdit at two scroll offsets and two display scales. The optimized selection, IME, undo, mesh and AccessKit checks passed.

**Desktop rerun.** The [four release runs](workspace-examples/editor-viewport-return-desktop.json) used the E5.48b protocol with the same binary and editor pixel hash in all runs. Each checked 44 edits, 44 project switches and two saves. Both loaded runs completed two streams and indexed 1,200 files with local inference overlapping input. An earlier pilot overlapped compilation and is excluded. Values are p95 milliseconds.

| Run | Insert | Delete | Switch project | Widget |
|---|---:|---:|---:|---:|
| base | 33.75 | 29.82 | 38.43 | 3.13 |
| probe | 38.30 | 24.93 | 31.17 | 2.94 |
| probe-load | 48.85 | 44.22 | 51.76 | 3.54 |
| base-load | 42.65 | 50.50 | 51.52 | 3.65 |

Loaded switching was close in this sample. The earlier large gap did not repeat. This comparison does not isolate the effect of the two-document cache across projects. Visible insertion was slower in the experimental path in both conditions and stayed above 25 ms. Retain the default editor. True row virtualization still needs a way to seek to offscreen positions without shaping the entire document, while preserving wrapped selection, accessibility and input methods.

### E5.48d Paragraph edits

A leading newline used to change every fixed 16-line group. The experimental layouter now compares complete blocks from both ends, keeping the exact newline-aligned prefix and suffix. It measures the changed middle and balances small edits with one neighbouring block to avoid a cache entry per newline. EOF represents the last paragraph, including an empty paragraph after a final newline. Reused measurements keep cursor geometry. Visible meshes use the current text, syntax spans and font atlas.

The [release comparison](workspace-examples/editor-paragraph-edits.json) inserts 44 newlines with Enter and then removes them with Backspace at the front of the same 109,490-byte Rust and 116,400-byte Markdown documents. It discards the first four inputs of each kind. The harness updates source offsets between events and verifies the entire resulting text after every event. Values are p95 milliseconds for two runs of each path.

| Document and key | Prior viewport | Updated viewport | Default in updated build |
|---|---:|---:|---:|
| Rust Enter | 2.227 / 1.932 | 0.114 / 0.113 | 2.612 / 2.054 |
| Rust Backspace | 1.855 / 1.918 | 0.231 / 0.229 | 2.091 / 2.065 |
| Markdown Enter | 1.460 / 1.507 | 0.083 / 0.077 | 0.202 / 0.204 |
| Markdown Backspace | 1.645 / 1.533 | 0.186 / 0.186 | 0.202 / 0.200 |

Reproduce with the E5.48a optimized command and the filter `files::viewport::tests::compare_paragraph_edits`. This measures widget time only. The full optimized viewport suite passed four interaction checks and three timing comparisons. The new differential check compares row text, positions, newline flags and visible meshes with TextEdit after leading insertions, Unicode edits, multi-block removal, changed syntax and empty paragraphs.

On isolated Linux Xvfb with the probe enabled, inserting two blank lines before station_0001 saved exactly those two bytes. Find located the last function on line 1,404. Definition reached the function in util.rs and Back returned to the shifted call site. In Write, three leading newlines saved exactly and three Backspaces restored the 116,400 original bytes. These checks leave first layout, layout changes, arbitrary offscreen glyph storage, packaged latency and native assistive technology qualification open. The production editor remains unchanged.

### E5.49 Logical editor text

The Linux accessibility check reproduced a discrepancy between the saved draft and the text reported by AT-SPI. In the 521-character fixture, two right-to-left runs added seven redundant character positions. The first line was reported as “Aé 日 🌊 םולשלום ابحرمرحبا end”. The underlying Markdown contained “Aé 日 🌊 שלום مرحبا end”.

egui 0.36.2 derives keyboard offsets and AccessKit text from glyph entries. Descending cluster offsets can leave additional zero-advance entries after shaping. QT's [editor adapter](../crates/qt-app/src/files/logical.rs) uses the original paragraph to restore logical characters. It preserves the rendered mesh and removes only surplus zero-advance, unpainted entries from the affected script ranges. It leaves a paragraph alone when there are too few eligible entries. The same adapter covers plain and styled document layouts, Focus and the optional viewport.

The private Linux AT-SPI check reads the full field, moves by keyboard from offset 0 to 7, selects through offset 17, replaces the Hebrew and Arabic words with one character and checks the edited field before saving. Undo and Save recover every byte. Select All spans 0–521. A separate widget regression checks logical AccessKit text runs across 40 lines in proportional and highlighted source views, including offscreen rows.

This fixes the verified logical text and downstream offset errors. egui still reports left-to-right direction on the runs. [E5.63](#e563-mixed-direction-editor-geometry) adds a visual mapping for verified reversed words. Complex combining sequences and right-to-left paragraph layout remain open. Matching the selected bytes alone cannot establish those properties.

### E5.50 Linux input methods

A private IBus daemon with the Cangjie 5 table supplied real XIM input to the Linux desktop. Pressing A displayed the [underlined preedit](workspace-examples/editor-cangjie.png). The AT-SPI value and disk bytes stayed unchanged. Escape cancelled composition. Repeating A and pressing Space committed 日 once at the first position. The saved file contained exactly that prefix and the original draft. One undo and save restored the file. This exercised the desktop window, input method and editor adapter on Xvfb. The isolated setup disabled the IBus panel, so placement of a system candidate window on physical displays is still open. The separate Ctrl+Shift+U shortcut with the US keyboard engine produced literal input in this setup and is not qualified.

### E5.51 Spoken editor navigation

Orca focused Harbour.md and sent the first line, “The pier is quiet.” and the first line again to Speech Dispatcher after Down and Up. AT-SPI caret offsets were 0, 22 and 0. The check requires both Orca's speech output and the strings submitted to Speech Dispatcher in that order. It uses eSpeak NG with a private ALSA null device. No audible pronunciation, braille display or physical monitor result is implied.

Run [the private desktop harness](../sdk/check-editor-accessibility.py) with system Python, PyGObject, AT-SPI, Xvfb, XTest, xwininfo, D-Bus and the Linux fallback fonts. The optional checks need IBus, xprop and the Cangjie 5 table, or Orca, Speech Dispatcher and its eSpeak NG module. Each invocation creates a disposable home, display, bus and Markdown project. The viewport checks require the load probe build. Omit the feature and viewport flag for a normal build.

```sh
cargo build --locked -p qt-app --features editor-load-probe
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode --ibus
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode --orca
done
```

### E5.52 Native Wayland editor

The harness runs Sway inside a private Xvfb display to obtain a keyboard and pointer. Xwayland is disabled. QT receives only the private Wayland socket. Before interacting, the harness checks the focused native `xdg_shell` surface against the child PID and QT app ID. It rechecks focus before sending input. Both editor paths exposed all 521 characters through AT-SPI, selected offsets 7–17 and saved the expected replacement. Undo and save restored the original bytes.

Install Sway and swaymsg alongside the E5.51 prerequisites. The test uses Pixman and a fallback Vulkan adapter (Mesa Lavapipe here). The default adapter on the initial headless Pixman output reported no presentation modes and Bevy failed at startup. Production GPU selection remains unchanged.

```sh
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode --wayland
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode --wayland --orca --outer-orca
done
```

With `--outer-orca`, Orca monitors the private Xvfb keyboard while QT remains a native Wayland client. Both editor paths sent the expected lines to Orca and Speech Dispatcher at offsets 0, 22 and 0. Omit `--outer-orca` to reproduce the outstanding native reader check. Under Sway, Orca received the caret events and spoke the initial line, but classified the movement reason as unknown and skipped the next two announcements. Native Orca navigation subsequently passed under [headless GNOME](#e561-native-orca-navigation). Sway keyboard monitoring, real input method engines, accelerated rendering and physical displays remain separate checks.

The viewport speech check missed an announcement once in each of the X11 and outer-seat runs while probes overlapped. Both passed on rerun. The harness now allows one additional second after Orca opens its log for listener registration. The log buffers startup messages, so this delay is heuristic. Run the probes individually and retain any missing-line failures.

### E5.53 Wayland composition

Both the ordinary editor and viewport build showed [the underlined にほん candidate](workspace-examples/editor-wayland-preedit.png) below the caret. The test captured this region with Grim directly from Sway. Reading the outer Xvfb pixels gave a distorted image in this Pixman setup. Cancellation restored the original region exactly, and the second preedit reproduced the same candidate. AT-SPI continued to report the original text at offset zero and disk bytes stayed unchanged. Committing 日本 moved the caret to offset two, save wrote exactly one prefix and one undo and save restored the draft.

Use the E5.52 setup with Grim, a C compiler, pkg-config, wayland-scanner and libwayland-client development headers. The [test input method](../sdk/wayland-ime.c) is compiled in the disposable directory from the input-method-v2 protocol bundled with the workspace's locked Wayland dependency. It receives a socket already connected to the private compositor and never grabs the keyboard. The compositor forwards real protocol events to the native QT client. This exercises composition handling independently of any language engine, physical key sequence or OS candidate window.

```sh
xml=$(find "${CARGO_HOME:-$HOME/.cargo}/registry/src" -path '*/wayland-protocols-misc-0.3.12/protocols/input-method-unstable-v2.xml' -print -quit)
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode --wayland --wayland-ime "$xml"
done
```

### E5.54 Composition over selected prose

The E5.53 command also selects `Aé 日 🌊` backwards with Shift+Left. On both editor paths, the live accessibility value kept the complete 521-character draft, the selection at offsets 0–6 and the caret at zero during composition and after cancellation. The next composition replaced only those six characters with 日本. The saved bytes matched the expected replacement and unchanged suffix. One undo and save restored every original byte. This covers a supplementary code point, without establishing bidirectional cursor or grapheme-cluster behavior.

### E5.55 Return to highlighted source

Develop keeps at most two sets of style ranges per project editor. Returning to an unchanged tab uses the existing roles even while a different tab is parsing. A weak revision marker excludes results after editing, disk reload or close. A late completion for a parked tab cannot displace the active revision. The worker limit stays at one. Neither the source nor a font atlas is retained by the style cache.

In isolated Xvfb, opening a 109,551-byte Rust file and its helper requested two parses. Returning to each added none. Inserting a digit into the first function changed 0 to 70. Four tab switches later the [unsaved edit remained highlighted](workspace-examples/syntax-return.png), the source file was byte-identical and the total was three parses. An external replacement of the clean helper changed `beacon` to `lantern` and added precisely one request. Two further switches kept the total at four. The probe build logs only `qt syntax parse requested` for each dispatch when `QT_EDITOR_TIMINGS` is set. These counts establish reuse, not a presentation latency result.

The focused test queues a response while the user returns to an older tab, invalidates a queued revision with a Unicode edit and closes a cached document. It checks that a late result cannot evict the active document or resurrect obsolete ranges.

### E5.56 Stable document tabs

Opening a file adds it to the right. Choosing an existing document in a tab or Explorer leaves the strip in place. **Close active** returns to the most recently used remaining document. Tabs with the same filename display [their project-relative paths](workspace-examples/editor-duplicate-tabs.png). The full path is also available on hover.

The version 2 private recovery file stores each tab's position alongside its selection. The record sequence still represents activation history. Version 1 is accepted and uses its original sequence as the initial strip order. Earlier builds reject version 2, so save open drafts before downgrading. No project files or dock layout formats change.

The isolated Linux desktop check opened Amber, Birch and Coral in the preceding build and interrupted it after an unsaved Coral edit. The updated build restored all three and the draft. After switching via the strip and Explorer, editing Amber and selecting its 28 characters, another forced interruption left the activation sequence Coral, Birch, Amber and strip positions 2, 1, 0. On restart [Ctrl+2 restored the selection](workspace-examples/editor-stable-tabs.png) in the first tab. Closing dirty Amber was refused. Closing clean Birch returned to Amber with Coral still open. Opening north/Amber.md appended a separate tab. The three original files remained unchanged.

### E5.57 Cached cross-project Activity preview

[The editor harness](../sdk/measure-editor.py) opens a 98,733-byte Markdown file in Develop, starts two real assistant threads against a loopback streaming server in project-second, and returns to project-first. It inserts an unsaved `w` at the beginning. F4 opens [the running thread in project-second](workspace-examples/activity-preview-load.png) and Escape closes it. Both projects are already open. The summary and document region hashes in the [measurements](workspace-examples/activity-preview-load.json) match the reference screenshot across runs.

Each run calibrates the open and closed pixels and discards two additional warmup pairs. The timer starts immediately before XTest key injection and ends on the first exact match of the summary region, polled every 2 ms. The test checks the editor body on both transitions and checks the project and file on dismissal, outside the timer. Backspace must reverse the edit without a focus click. Disk bytes must remain unchanged. Both streamed replies must match their complete saved transcripts. The final harness also compares the complete recovery draft and caret before and after the measured pairs.

The combined runs add a 1,200-file scan and four-thread SmolLM2 CPU generation inside QT. The index worker confirms it is still scanning after the last measured transition. The overlap counts below include only complete key-to-pixel intervals contained within a generation reported by then. Host busy percentage comes from aggregate Linux CPU ticks excluding idle and I/O wait. It includes QT and unrelated work.

```sh
cargo build --release --locked -p qt-app --features editor-load-probe
for hz in 60 120; do
  python3 sdk/measure-editor.py target/release/qt --trace --streams --peek --hz "$hz"
  python3 sdk/measure-editor.py target/release/qt --trace --streams --peek --hz "$hz" \
    --in-process --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
done
```

Each row reports 20 opens and 20 closes. The final four runs include the two full checkpoint comparisons. Host counters were added after the first two runs.

| Xvfb Hz | Workload | Host busy | Open p95 ms | Close p95 ms | Inside generation, open / close |
|---:|---|---:|---:|---:|---:|
| 60 | Two streams, contended | — | 191.06 | 125.06 | — |
| 60 | Combined | — | 63.63 | 52.55 | 18 / 16 |
| 120 | Combined | 77.2% | 155.56 | 126.41 | 15 / 17 |
| 120 | Two streams | 33.4% | 80.66 | 95.66 | — |
| 60 | Two streams | 17.4% | 66.88 | 38.04 | — |
| 60 | Combined | 38.9% | 63.66 | 43.17 | 15 / 18 |
| 120 | Combined | 55.6% | 125.87 | 107.95 | 19 / 17 |

All 280 timed transitions matched the calibrated pixels and all 14 replies completed. The four combined runs each finished indexing 1,200 files. Both combined 120 Hz runs missed the proposed 100 ms target in both directions. The first stream-only trial coincided with other CPU-heavy workloads. Runs on this shared host cannot isolate refresh rate or inference as the cause. These are virtual display observations. They do not measure physical presentation or a spatial camera transform. The original typing and switching path also passed a smoke check with eight edits, eight switches and two saved byte transitions.

### E5.58 Activity preview focus latency

The E5.57 command with `--trace` now matches each F4 and Escape to the Linux monotonic timestamps at First, Last, extraction, render entry and render return. It rejects missing or extra key frames and out-of-order observations. The signed residual ends at the first exact pixel match. It can include a subsequent frame or be slightly negative if the sampled region was already visible before render returned. The `at_p95` object describes the stages of one actual event, sorted by total latency.

During the initial combined 120 Hz run, the p95 opening took 153.42 ms on a host at 90.9% aggregate CPU use. Dispatch took 30.18 ms, the main schedule 7.35 ms, handoff 43.71 ms, preparation 5.67 ms and render 20.77 ms. The remaining 45.73 ms warranted a closer look at the first changed pixels.

The harness records the first intermediate summary strip when it differs from both the old and fully rendered states. The calibrated crop begins at (22, 56) and is 190 × 20 pixels. With two streams, all 20 pipelined and 20 serial openings in the instrumented controls changed only row 17 between the intermediate and final states. That row contains the focus underline. Median time from partial to complete was 16.70 ms pipelined and 21.80 ms serial. Disabling pipelining did not eliminate this second paint.

The label used to request focus after painting. The host now gives the incoming summary focus before adding the label, scoped to the preview generation. An initial sizing pass can disable the widget, so the host rechecks the response and restores focus if needed. The keyboard test exercises two projects with the same session name, checks the underline on cached opens, checks fresh accessibility identities and confirms Tab and Escape navigation.

[Release measurements](workspace-examples/activity-preview-phases.json) used 120 Hz Xvfb, 20 measured opens and closes per run and two additional warmup pairs. Use the E5.57 commands at 120 Hz. Append `--serial` to the stream-only command for the serial control. The first two traces predate the intermediate pixel check.

| Workload | Focus timing | Host busy | Open p95 ms | Close p95 ms | Partial opens observed |
|---|---|---:|---:|---:|---:|
| Streams | After paint | 25.4% | 64.75 | 48.22 | 20 |
| Streams | Before paint | 23.3% | 45.03 | 45.87 | 0 |
| Streams, serial | After paint | 18.2% | 64.54 | 46.88 | 20 |
| Streams, serial | Before paint | 19.8% | 41.26 | 43.57 | 0 |
| Combined | After paint | 90.9% | 153.42 | 103.88 | Unmeasured |
| Combined | Before paint | 59.4% | 122.06 | 122.22 | 0 |

The final three runs had no observed intermediate summary at the 2 ms polling interval. All seven traces matched the same summary and draft pixel hashes, both recovery snapshots per run and 14 complete assistant replies. A separate private AT-SPI session verified F4 focused running thread a in project-second, Tab reached Pin, F4 moved to b, Escape restored article.md, and reopening a gave a fresh label identity. Both escapes returned to the same accessible editor.

The combined p95 opening still spent 39.65 ms in dispatch, 33.22 ms in handoff and 40.10 ms in render, with 6.56 ms in the main schedule, 5.33 ms in preparation and a −2.81 ms residual. Different host utilization prevents attributing the combined timing difference solely to focus. Retain Bevy's normal rendering configuration and keep the 100 ms gate open.

### E5.59 Quick Activity and editor shortcuts

A quick chord can press and release its modifier between desktop frames. The old adapter read the final modifier state for the configured Activity key. In a private Xvfb and AT-SPI session with two live project-second streams, both Shift+F4 variants incorrectly opened thread a from the editor. Alt+F4 and Ctrl+F4 also opened thread a.

The desktop now reconstructs modifier state at each F2, F3, F4, Escape and arrow event. Activity processes separate presses and dismissals in order, suppresses held-key cycling and presents only the final result. Plain Escape dismisses an open preview. Alt and Ctrl combinations remain available to their other handlers. A window manager can intercept its own shortcuts before QT receives them.

The updated Linux desktop returned thread b from the editor with either Shift key and thread a with plain F4. Alt+F4 and Ctrl+F4 left the editor focused. Each preview dismissal restored the same accessible article.md entry. With a leading unsaved character, Shift+Right selected offsets 1–2 and Ctrl+Left moved from offset 5 to 3 at the start of AI. The original Markdown remained unchanged. A separate two-stream editor run verified eight project history transitions, eight edits and two saved byte transitions. These checks use a private virtual desktop without a window manager.

The Bevy regression test submits complete chords in one update. The Activity regression checks two forward presses in one batch, a held repeat, an unrelated Alt chord and both orderings of Escape and a new preview. The private desktop used the default F4 binding. F2 and F3 modifier translation is covered in the Bevy test.

### E5.60 Installed component workers

The desktop CI matrix builds two versions of the same planar arm guest for
`wasm32-unknown-unknown`. The first uses `wasm-test-trap`. The second is the
ordinary provider. Run the checks locally with the Rust target installed:

```sh
export QT_WORKER_FIXTURES="$(mktemp -d)"
guest="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/debug/qt_kinematics_wasm.wasm"
cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown --features wasm-test-trap
cp "$guest" "$QT_WORKER_FIXTURES/trap.wasm"
cargo build --locked -p qt-kinematics-wasm --target wasm32-unknown-unknown
cp "$guest" "$QT_WORKER_FIXTURES/healthy.wasm"
cargo test --locked -p qt-cli --test workbench_worker -- --include-ignored
cargo test --locked -p qt-extensions --lib workbench::component_worker
```

The CLI test uses a temporary existing project. It componentizes, packs,
installs, enables and explicitly selects each Wasm revision. Native execution
receives no trust. A sandbox failure must leave one failed job. After selecting
the healthy replacement, the same request must return (5, 0) and record one
success with a different request ID and provider digest. The ordinary workspace
suite runs the Bookmarks test. The extra CI step runs both CLI checks because
the Wasm test requires compiled fixtures.

The Unix child checks the real component entry path with an empty request.
It inspects both hard and soft CPU, core and file limits after the read fails,
including a run with a tighter inherited file limit. Linux also checks address
space. The parent retains its original limits. The portable supervisor test
waits for a child to hold a file lock before timing out or cancelling it.
The parent must regain the lock in both cases. Linux additionally checks
that the child PID is gone. Native Windows job limits and macOS allocation
accounting have separate child tests.

The x64 Windows release on dell passed the Bookmarks and Wasm scenarios in
a fresh project with a system-only PATH. The tested CLI matched the executable
inside the ZIP by SHA-256. Three additional native tests passed against the
same source with the frozen MSVC release profile. The supervisor regained the
child lock on timeout and cancellation, the Windows kernel reported the job
limits, and two publishers racing for one package destination produced one
winner. This was a filtered test run with 94 other tests excluded.

On macbook (macOS 26.6.2 arm64, Rust 1.98.1), four native unit tests
passed and 98 unrelated tests were filtered out. The CLI integration target
passed both tests including the opt-in trap fixture. This isolated debug
build used the locked dependencies and omitted the optional llama.cpp source.
No model, signing identity, GPU or desktop session was needed. The local
tests exercise the platforms in the CI matrix independently of hosted CI.

```sh
cargo test --locked -p qt-extensions --lib -- \
  worker_caps_are_local_and_respect_inherited_limits \
  stalled_worker_is_reaped_on_timeout_or_cancellation \
  budget_is_process_local_and_bounds_churn \
  concurrent_publishers_cannot_replace_an_installed_package --test-threads=1
```

The child's 1 GiB Rust allocation counter charged zeroed allocations and
growth and did not credit freed space. A failed reservation preserved the
existing contents. Native mappings and stacks are outside that counter.
Keep the broader memory containment gate open.

### E5.61 Native Orca navigation

The Bevy window received AccessKit action requests while egui only published
its tree. AT-SPI reported a successful click on Harbour.md but the file stayed
closed. QT now forwards each Bevy action to the primary egui input pass.
This lets egui resolve the widget, action and enabled state in its own tree.

The [GNOME harness](../sdk/qt_mutter.py) uses a disposable home, session bus
and headless GNOME Shell with Xwayland disabled. It compares the process
behind Mutter's input service with the compositor it launched and checks
that the accessibility manager has the same bus owner. It addresses the
unique owner for the lifetime of the session. QT and Orca receive only the
private Wayland socket. No host display or outer X11 keyboard is required.

Run these probes individually with GNOME Shell (tested with 50.1), Orca
(50.3), the E5.51 speech dependencies and software Vulkan rendering:

```sh
cargo build --locked -p qt-app --features editor-load-probe
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mutter $mode
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mutter $mode --orca
done
```

The harness locates the active frame by QT's process ID. AT-SPI invokes the
Explorer file button, then Write. The test requires the named Markdown entry
and Write layout button to appear. It grabs editor focus through AT-SPI and
checks the focused state before sending Ctrl+Home. Navigation and editing
then use Mutter's private keyboard. Speech Dispatcher runs with null audio.

On both editor paths Orca and Speech Dispatcher reported the opening
mixed-language line, “The pier is quiet.”, then the opening line again at
offsets 0, 22 and 0. The original bytes remained unchanged. The Sway
keyboard-service gap is compositor-specific. This check covers neither
physical audio nor keyboard monitoring on every Wayland compositor.

### E5.62 Same-frame selection shortcuts

The GNOME probe exposed two failures with quick key sequences. Ctrl+Home
could leave the caret at the end of the document. Ctrl+A over a ten-character
selection could leave 512 characters and caret 8 instead of selecting all
521. QT now reconstructs modifiers for A, Home and End from Bevy key order
alongside the existing save and undo handling. The same-frame regression
checks an ordinary character, command chords, accidental text before a key,
and AltGr together.

The GNOME test sends the navigation and Select All chords with no artificial
delay between modifier and key transitions. Undo can return to the initial
caret or the later selection depending on the last egui undo checkpoint.
The test checks the restored text at document start and deliberately selects
offsets 7–17 again before Select All. It then checks the complete selection,
both document boundaries and disk bytes. This does not promise exact cursor
restoration by undo.

### E5.63 Mixed-direction editor geometry

In the isolated Write fixture, the font shaper produced four distinct cells
for שלום in visual order ם, ו, ל, ש and five for مرحبا in order ا, ب, ح, ر, م.
Relabelling the cells with the source characters repaired text offsets in
E5.49. It still placed the caret one character into either word one cell from
the left, instead of one cell from the right.

The [document adapter](../crates/qt-app/src/files/logical.rs) checks the
actual shaped order before assigning logical characters. When a run is
exactly reversed and each letter has a distinct inked cell, it maps the
source boundaries onto the original glyph positions. It uses those positions
for pointer hits, the painted caret, partial selections and the IME cursor
rectangle. TextEdit still owns source offsets, undo and keyboard movement.
A partial selection can paint in separate pieces across direction changes.
A full intervening word stays contiguous. The viewport caches corrected
offscreen text geometry and builds visual mappings with the visible meshes.

With the E5.51 Linux fallback fonts and private X11 prerequisites:

```sh
cargo test --locked -p qt-app reversed_word_click -- --ignored
cargo build --locked -p qt-app --features editor-load-probe
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mixed $mode
done
```

The widget regression checks the caret line and selection rectangle vertices
against the shaped positions and verifies the replacement in the document.
The desktop probe uses the existing left-to-right AT-SPI cell bounds to
locate the rightmost visible letter of each word. Clicking its left edge must
place the source caret at 8 for Hebrew and 13 for Arabic. After [E5.65](#e565-visual-horizontal-navigation), Shift+Left selects
only ל or ر. Replacing it with x must yield שxום or مxحبا without touching any
other bytes. Saving, undoing and saving again must recover the original.

The check covers these words in a left-to-right paragraph. The original check used logical arrow navigation and left-to-right AccessKit cells.
Full paragraph reordering, ambiguous wrap boundaries,
ligatures, combining marks, mixed-font clusters and physical IME candidate
placement remain unqualified. The [combined input test](#e564-combined-editor-input) checks clicks and
committed text in the same frame.

### E5.64 Combined editor input

A single egui frame with a primary click followed by text inserted at the
old caret. For example, typing 🌊 after clicking just after the p in “old
pier end” produced “🌊old pier end”. The same problem occurred inside שלום.
TextEdit handles text before pointer interaction within a pass.

The [document input adapter](../crates/qt-app/src/files/input_order.rs)
retains the events before the click in the first pass. It asks egui for a
second pass in the same frame only when the enabled editor receives the
press and editor input follows it. The first pass resolves selection and
shaped-word hit testing. The second delivers the following events in order,
bound to the original editor ID, focus and frame. The adapter does not remove
any events when the context cannot grant a second pass.

The widget checks use a single RawInput batch and inspect the buffer before
another frame, the insertion caret, absence of replay and one-step undo.
The X11 check stops only the disposable QT child on private Xvfb while queuing
a pointer move, click and keystroke. It verifies the live AT-SPI text, exact
save and undo on both Hebrew and Arabic hits. The widget test establishes
one-frame timing. The desktop test covers queued input through the OS.

```sh
cargo test --locked -p qt-app click_then_text -- --include-ignored
cargo build --locked -p qt-app --features editor-load-probe
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --click-type $mode
done
```

This verifies the order supplied by egui. Native keyboard and pointer event
ordering across different Bevy message streams and multiple separate clicks
within one frame remain outside this check.


### E5.65 Visual horizontal navigation

On the earlier Linux build, Left at Hebrew offset 8 moved to 7. The first
character to the left is at offset 9. The focused editor now uses its last
painted geometry for plain horizontal keys and Shift selection within a
verified reversed word. It rejects a different widget, stale frame or changed
text. A batch of arrows before insertion resolves to a logical source range
before TextEdit applies the edit. The [continuous selection check](#e568-continuous-mixed-script-selection) covers Shift across word boundaries.
Modified word navigation, ambiguous shaping and full paragraph layout remain
native. Events following an edit in the same input batch use native navigation.

Both private X11 runs of `sdk/check-editor-accessibility.py --mixed` passed
Left, Right, Shift+Left, collapse, partial replacement, save and undo for
Hebrew and Arabic. The explicit `visual_arrows_traverse` widget test also
crosses both edges, selects only the preceding space and types after four
horizontal key events in one input batch.

### E5.66 Mixed-script layout cost

The optimized widget test compared 1,200 lines of Latin prose (116,400 bytes)
and the same number of characters with two reversed words per line (127,200
bytes). Both paths found all 2,400 runs before timing. Each pass discarded
four warmups and measured 40 distinct leading insertions, then 40 scroll
positions. Every frame checked source fidelity. The order was default,
viewport, viewport, default. Values are the two p95 observations in ms.

| Text | Editor | Typing | Scroll |
| --- | --- | --- | --- |
| Latin | Default | 0.594 / 0.394 | 0.125 / 0.098 |
| Latin | Viewport | 0.256 / 0.263 | 0.469 / 0.458 |
| Mixed | Default | 9.627 / 8.565 | 4.188 / 4.253 |
| Mixed | Viewport | 5.854 / 6.287 | 3.753 / 3.293 |

Mixed text remained substantially more expensive. The viewport reduced
mixed typing time but increased Latin scroll time. The experiment remains
opt-in. The test excludes presentation, AccessKit publication, system input
latency and the desktop event loop. It ran on a shared Linux host.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo test --release --locked -p qt-app --features editor-load-probe \
  --bin qt compare_mixed_prose -- --ignored --nocapture --test-threads=1
```

### E5.67 Accessible character geometry

The editor splits an AccessKit text run at the edges of each verified
reversed word. Each piece retains source text, UTF-8 character lengths and
word starts. Within a right-to-left piece the character positions measure
from its right edge. The pieces share a line and remain in logical order.
The adapter translates selection endpoints in both directions, so external
selection requests still reach the original egui widget. A backwards request
from Arabic offset 14 to Hebrew offset 8 selected exactly “לום مر” on both
paths. The next insertion replaced only that range.

The viewport previously put logical characters into offscreen metrics too
early. On a 1,200-line draft only 96 of 2,400 reversed words remained
identifiable. Preserving shaped order until the final document layout
restored all 2,400. A reversal must be verifiable on one painted row. Ambiguous
shaping stays native. The later chunk check below covers words that span
more than one linked AccessKit node.

On private Xvfb the check asked AT-SPI for the actual first source letter
instead of querying the last character as a proxy. Every successive source
letter in שלום and مرحبا had a smaller x coordinate on the same line.
Clicks, queued typing, partial replacement, save and undo passed. In native
headless GNOME, Orca and Speech Dispatcher received both lines in order at
offsets 0, 22 and 0. This used null audio. Both editor paths passed.

```sh
cargo test --locked -p qt-app --bin qt directional_accessibility -- --ignored
cargo build --locked -p qt-app --features editor-load-probe
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mixed $mode
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --click-type $mode
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mutter --orca $mode
done
```

#### Long text runs and shaped clusters

egui 0.36 links text runs after 255 characters. The previous direction
adapter skipped linked runs. It now reflects each fragment within the
whole verified word, keeps adjacent nodes linked in both directions, and
translates selection endpoints back to the original chunks. A frame without
a new accessibility tree retains the mapping that the reader last saw.

On Linux the four focused widget checks exercised both editor paths.
A Hebrew word at offsets 253–257 crossed a linked run boundary. A backward
selection from 256 to 254 selected exactly “לו” and replaced it once.
A separate selection spanning Hebrew and Arabic painted three highlights
over one continuous source range. The test inspected all twelve vertices
of those highlights. This keeps a single logical selection.

A DejaVu Serif fixture checked actual inkless, zero-advance continuations
for fi, ff and e with a combining acute, then replaced and undid each
cluster through the editor. A second fixture checked 16-line block edges
and soft wraps in prose and code. Both editor paths returned the same
cursor positions, visible glyph meshes and source. Ligature checks depend
on the named font.

Six private X11 runs with AT-SPI passed. The test pads the line with
zero-width spaces so the word crosses the run boundary without wrapping.
The ordinary editor, experimental viewport and formatted Page each passed
both the hit/selection test and queued typing, followed by exact save and
undo. This exercise did not measure speech or physical displays.

```sh
cargo test -p qt-app --bin qt -- --include-ignored viewport::tests::boundaries directional_accessibility_roundtrips_backward_selection
cargo build -p qt-app --features editor-load-probe
for mode in '' --viewport --formatted; do
  for check in --mixed --click-type; do
    env -u DISPLAY -u WAYLAND_DISPLAY /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --chunk $check $mode
  done
done
```

### E5.68 Continuous mixed-script selection

With horizontal movement corrected, seven Right presses from Home reached
the left edge of שלום (offset 11). The old shortcut sequence selected only
7–11 instead of the intended 7–17. A separate problem appeared when Shift
extension recalculated direction on every step. At a boundary it could
alternate between shrinking and extending.

The keyboard now chooses a source direction on the first Shift step and
retains it for the matching nonempty range. Each step changes the active
endpoint by one character. A collapsed range releases that direction. This
keeps selections contiguous in the source and does not implement disjoint
visual selections across multiple runs.

The desktop check walks to the right edge of שלום, verifies offset 7, then
checks the exact selection and active offset after each of ten Shift+Right
presses. On private X11 and native GNOME Wayland both editor paths reached
17, replaced the phrase once, saved, restored the original bytes on undo
and selected all 521 characters. GNOME also repeated the selection after
undo and checked Ctrl+Home and Ctrl+End. The X11 partial-word checks passed
again on both paths.

```sh
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt $mode
  /usr/bin/python3 sdk/check-editor-accessibility.py target/debug/qt --mutter $mode
done
```

### E5.69 Reuse directional layout offscreen

The experimental viewport used to discard visual order too early or repair
every paragraph again on each scroll. A cached block now keeps its logical
cells and the relative ranges of verified reversed words. Its ink is still
discarded. Visible blocks use current styles and the current font atlas.
Joining blocks shifts each range by the number of corrected cells plus one
newline for each preceding block. An edit or a change in width, font, scale
or line spacing still invalidates the affected metrics.

### E5.70 Default editor directional reuse

The main editor can also reuse a previous correction. The focused editor
retains a weak reference to the raw egui layout with its navigation geometry.
On an exact cache hit it reuses the matching corrected layout. When typing
changes part of a document, a paragraph is eligible only when all of its
shaped rows share their original allocations and line boundaries. Reusing
row data preserves the new vertical placement. Word ranges are rebased
against the new cell offsets. No second document cache is added.

Two optimized passes of the E5.66 workload produced the following p95
times in milliseconds on a shared Linux host. The first two columns use
the same benchmark run before either change. The last two show the final
suite with both changes. These include text layout and widget work only.

| Path and fixture | Typing before | Scroll before | Typing after | Scroll after |
| --- | --- | --- | --- | --- |
| Default mixed | 7.967 / 6.882 | 3.143 / 3.378 | 0.749 / 0.593 | 0.030 / 0.031 |
| Viewport mixed | 4.326 / 4.308 | 2.595 / 2.734 | 0.584 / 0.574 | 1.105 / 1.102 |
| Default Latin | 0.378 / 0.363 | 0.082 / 0.087 | 0.575 / 0.532 | 0.125 / 0.123 |
| Viewport Latin | 0.231 / 0.228 | 0.412 / 0.416 | 0.188 / 0.183 | 0.555 / 0.553 |

The Latin controls varied, including slower default typing in the last
run. The intermediate viewport-only run reached 0.357–0.361 ms mixed
typing and 0.702–0.712 ms scrolling. The separate styled Rust fixture
(109,490 bytes) measured 0.157 ms viewport typing before and 0.165–0.167
ms after. Avoid interpreting sub-millisecond differences as consistent
wins. Keep the viewport opt-in. It still needs full initial geometry.

The 16 optimized checks included equal-byte replacements, leading wrapped
text, blank lines, scale and theme changes, exact glyph and AccessKit offsets,
selection across rows, IME, undo, syntax and both timing workloads. Private
X11 and GNOME checks verified Hebrew and Arabic editing, opening a selection
through both words, save and undo on both paths.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo test --release --locked -p qt-app --features editor-load-probe \
  --bin qt -- files::viewport::tests --include-ignored --test-threads=1 --nocapture
```

### E5.71 Loaded mixed-prose desktop

The Linux desktop harness now accepts `--mixed-prose`. It writes the same
127,200 UTF-8 bytes as the E5.66 fixture and checks the original bytes again
after the save round trip. The fixture SHA-256 was
`55372379349be30552e69c78faa9a495d3613134e5a30b66edfd399330fa9247`.
The optimized feature build used the E5.66 profile with the hash
`5cf8df2082be255e27d5b2d67d1f943933c9fe2756dc7b657c0de13e9b9943a4`.

Runs used private 60 Hz Xvfb, two loopback assistant streams, 1,200 indexed
files and in-process CPU generation. Both projects were warm. The table shows
p95 milliseconds from injected input to changed pixels. Widget time covers
only the editor. Two 20-pair viewport attempts failed the generation overlap
check and are excluded. The longer run passed. Sample counts and concurrent
machine load differed, so these are separate observations.

| Path | Timed pairs | Insert | Delete | Switch | Widget | Edits / switches within generation |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Default | 20 | 87.55 | 107.00 | 67.80 | 6.96 | 39 / 39 |
| Viewport | 40 | 165.20 | 180.62 | 46.41 | 10.68 | 75 / 69 |

Including warmups, the two accepted runs verified 128 edit transitions and
128 project switches. Each run also inserted and saved a character, then
deleted and saved it, confirmed both streams finished and waited for the
index to finish. The switch target passed. Typing remained above target.

### E5.72 On-demand accessibility output

The primary egui context follows Bevy’s native accessibility request after
input processing and before the pass begins. This skips building a tree
while no client has requested one. Input actions still travel through the
existing native bridge. The check runs each frame so a request after startup
does not require reopening the file or switching tabs.

Run the following with the optimized Linux editor-load-probe binary. Each
accessibility invocation starts an isolated session. The load harness uses
a private X display and temporary home without the desktop session bus.

```sh
for mode in '' --viewport; do
  for check in '--late-access' '--mixed' '--mutter' '--mutter --orca'; do
    /usr/bin/python3 sdk/check-editor-accessibility.py "$binary" $mode $check
  done
  python3 sdk/measure-editor.py "$binary" --streams --trace --in-process \
    --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf --mixed-prose --count 40 $mode
done
```

Both editors exposed the already-open 521-character buffer after enabling
AT-SPI while idle. Selection at offsets 7–17, replacement, undo and saved
bytes passed in late activation and native Mutter runs. The mixed-direction
checks passed Hebrew and Arabic hit testing, range replacement and undo.
Orca and Speech Dispatcher reported both lines in order with caret offsets
0, 22 and 0 on the default editor. The first viewport trial missed the
expected speech sequence despite correct offsets. Three independent retries
passed with improved failure diagnostics and unchanged assertions. These
checks used null audio. Speech reliability and physical audio remain open.

Formatting, strict workspace and probe Clippy passed. The serial locked
workspace suite passed 1,395 tests with 26 ignored. All 16 optimized editor
checks including timing controls passed on the preceding layout build.

The optimized probe SHA-256 was
`b79c9e2c5b8b51ab69b31db4c69fba357e5948571dd05aa4f489e3e528545c14`.
The table lists runs in execution order using the E5.71 workload and
40 measured pairs each. Times are p95 milliseconds. Each run verified 84
edits and 84 switches including warmups, two saves, both streams and the
1,200-file index. Generation counts varied on the shared host, so the
observed differences do not isolate the cost of accessibility alone.

| Build | Editor | Insert | Delete | Switch | Widget | Generations | Edits / switches within generation |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| On demand | Default | 47.05 | 48.53 | 60.17 | 1.34 | 50 | 78 / 73 |
| On demand | Viewport | 42.85 | 49.41 | 50.77 | 1.20 | 48 | 78 / 73 |
| E5.71 | Viewport | 238.89 | 294.69 | 87.45 | 20.45 | 24 | 79 / 75 |
| E5.71 | Default | 67.06 | 82.87 | 76.83 | 6.24 | 49 | 70 / 75 |

Both on-demand runs met the historical 50 ms typing comparison and the
100 ms switch target. Neither met 25 ms typing. In the four actual p95
edits, main processing took 2.46–3.51 ms. Default deletion spent 29.76 ms
in dispatch and viewport insertion spent 39.58 ms in the render interval.
That interval includes waiting and is not a GPU execution measurement.
These are isolated probe results. Packaged builds, loaded typing with an
active screen reader and physical displays need separate measurement.

### E5.73 Wrapped-row viewport

The experimental viewport now includes long drafts with fewer than 16
newlines from 8 KiB through 512 KiB. The first attempt to shape a substring
from a soft break changed a row from 561 to 560 points at scroll offset
1,500. The shipped experiment instead takes the original shaped rows from
egui’s font cache and limits the drawable meshes to the viewport and two
overscan lines. It keeps offscreen metrics for global cursor and accessibility
operations. An incompatible row falls back to full shaping. Exact block-local
syntax spans invalidate metrics when highlighting arrives. One alternate
per block allows the temporary plain layout to survive the next edit.

The E5.70 optimized command ran 18 viewport tests including the timing
controls. The single-paragraph variant of the 116,400-byte prose fixture
replaced each newline with a space. Across 40 warm scrolls in each of two
runs per path, peak output fell from 369,600 to 11,396 vertices. Widget
scroll p95 was 82–91 µs default and 125–142 µs experimental. Leading
Enter in styled Rust took 185–206 µs in the viewport after retaining the
alternate metrics. An intermediate single-layout cache took 4,896–4,965 µs.
These shared-host runs include concurrent compilation. The reduced mesh
count does not establish a latency win or a reduction in total retained
memory. Cold and changed paragraphs still require full shaping, and egui
can cache full meshes. The default editor stays unchanged.

Run `/usr/bin/python3 sdk/check-editor-accessibility.py "$binary" --wrapped`
with and without `--viewport`, then repeat with `--mutter`. On isolated
X11 and GNOME Wayland, both paths exposed the full 24,890-character buffer,
selected and replaced the last character, left disk unchanged before Save,
saved the edit, undid it, restored the original bytes and selected all.

### E5.74 Activity-aware release measurements

A quick Ctrl K failed when press and release arrived in one frame. The
desktop now recovers the command modifiers at keypress for the palette,
project and panel shortcuts and the F6–F10 navigation keys. The regression
includes a plain letter in the same frame and preserves AltGr text.

The [release harness](../sdk/measure-editor.py) uses that quick chord to
open the article, change projects and find Rust source. Companion → Chat
starts two independent streaming conversations. The probe samples the first
line of prose and the Rust function in one rectangle outside hover buttons,
the preview shadow and animated chrome. Typing runs keep Autosave enabled.
The Activity trial deliberately turns it off before inserting an unsaved
character, checks recovery bytes and selection twice, and requires Escape to
restore editor input without clicking. Both trials wait for complete replies.

[Linux x86-64 results](workspace-examples/activity-shell-load.json) are from
the same optimized Vulkan build before the E5.75 script boundary correction.
Each run indexed 1,200 files and overlapped live CPU inference. Two warm-up
cycles precede 30 samples per direction. The host was shared with other
builds and checks. These measurements establish observed latency under
contention and cannot isolate the effect of the renderer.

| Editor | Insert p95 | Delete p95 | Switch p95 | Preview p95 | Dismiss p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Default | 49.05 ms | 42.22 ms | 81.85 ms | 49.12 ms | 38.42 ms |
| Experimental | 38.73 ms | 49.92 ms | 48.58 ms | 46.51 ms | 40.31 ms |

The cached switches and previews met 100 ms in these trials. Both editors
missed 25 ms typing. This is Xvfb at 60 Hz. Actual physical presentation,
120 Hz and cross-platform release performance remain open. Timing an
insertion at the start of a line does not verify interior Unicode offsets.

```sh
for mode in '' --viewport; do
  for task in --mixed-prose --peek; do
    python3 sdk/measure-editor.py "$binary" --trace --window-samples 1 --hz 60 \
      --streams --in-process --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf \
      "$task" --count 30 $mode
  done
done
```

### E5.75 Native accessibility after activity selection

The initial serif editor exposed 530 characters through AT-SPI for a
521-character document. A font run spanning adjacent scripts duplicated
zero-width continuations in Hebrew and Arabic. Counting a trailing space
as another continuation repaired the initial text but failed when a Latin
letter replaced an interior Hebrew letter. Both plain text layout paths
now split shaping sections at RTL script boundaries before correcting cell
offsets. Each section retains the original font, spacing and source byte
range. This covers the tested script transitions. It is not a general
Unicode bidi algorithm.

The optimized Linux binary had SHA-256
`3b2f66cfe536872347eeab15585448e46575e5689e2b522aa50067d92d0e22d6`.
Use the [accessibility probe](../sdk/check-editor-accessibility.py) on
isolated displays. The headless GNOME test activates Harbour.md in Navigator,
checks the Manuscript control, and focuses the resulting text entry via AT-SPI.

```sh
for mode in '' --viewport; do
  for check in '--mixed' '--click-type' '--late-access' '--mutter' \
               '--mutter --wrapped' '--mutter --orca'; do
    /usr/bin/python3 sdk/check-editor-accessibility.py "$binary" $mode $check
  done
done
```

All twelve runs passed. X11 verified hit testing, visual arrows, selection,
interior replacement, queued pointer plus key, and late activation. Both
late activation and Wayland checked offsets 7–17 and all 521 characters.
The wrapped Wayland trial replaced the last character of a 24,890-character
paragraph, saved, undid, restored the original bytes and selected all. The
Orca tests observed the two expected lines at offsets 0, 22 and 0.

The two corrected runs in the [measurement data](workspace-examples/activity-shell-load.json)
used ten samples per direction with two streams and no model or index load.
Both verified saves and complete replies. Neither met 25 ms typing p95.
The short runs shared the machine with other checks and cannot establish
a performance ranking or replace the combined-load release gate.

### E5.76 Private speech output

Run the following twice with a fresh private bus each time, serially.
The ALSA file plugin feeds a null device and captures only temporary PCM.
Orca refused a concurrent instance during setup. No existing reader was replaced.

```sh
for mode in '' --viewport; do
  /usr/bin/python3 sdk/check-editor-accessibility.py "$binary" \
    --mutter --orca --speech-pcm $mode
done
```

| Editor | Trial | Initial focus | Down | Up |
| --- | ---: | ---: | ---: | ---: |
| Default | 1 | 705809 | 35815 | 282835 |
| Default | 2 | 693012 | 35815 | 282835 |
| Experimental | 1 | 683041 | 35815 | 282835 |
| Experimental | 2 | 532231 | 35795 | 282910 |

Values count nonzero PCM bytes per observation interval. Initial focus can
include window announcements. The independent Orca and Speech Dispatcher
logs matched the expected first, second and first lines in order. The
probe checks that synthesis produced output. It does not establish speaker
playback, intelligibility, or the cause of the earlier intermittent miss.

### E5.77 Autosave and responsive typing

The [isolated autosave check](../sdk/check-editor-autosave.py) runs with
`python3 sdk/check-editor-autosave.py target/redesign/qt-h`. Two pending
drafts saved after 2.03 and 2.05 seconds, a Focus edit saved after 2.02
seconds and the next autosave preserved an external change.

[Timing receipts](workspace-examples/e577/) use the Linux 60 Hz private
display. Times are p95 in milliseconds. The first pair tests removing
the per-edit delayed wake. The second pair uses the original wake behavior
on a 127,200-byte mixed-script draft under streaming and local generation.

| Trial | Samples per edit direction | Insert | Delete | Project switch |
| --- | ---: | ---: | ---: | ---: |
| Control | 12 | 39.53 | 34.38 | 55.27 |
| Remove delayed wake | 12 | 40.35 | 53.21 | 66.53 |
| Combined load, default | 30 | 48.94 | 40.24 | 81.79 |
| Combined load, experimental viewport | 30 | 53.00 | 43.20 | 52.11 |

The candidate showed no improvement and was reverted. Both combined-load
runs verified the saved files. The 25 ms typing target remains open.
Reproduce the latter pair with the following command, adding `--viewport`
for the second run.

```sh
python3 sdk/measure-editor.py target/redesign/qt-h --trace --window-samples 1 \
  --hz 60 --streams --in-process --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf \
  --mixed-prose --count 30
```

The [integrated Linux rerun](workspace-examples/e577/integrated-load.json)
includes exact build and test commands, executable, model and source hashes,
and stage timings. Both runs verified 64 edits and 64 switches including
warmup, two saves, two completed streams and 1,200 indexed files. On 60 Hz
Xvfb the default p95 was 52.35 ms insert, 49.58 ms delete and 63.12 ms
switch. The viewport measured 50.37, 49.68 and 65.01 ms respectively.
Widget p95 rose from 2.36 to 14.91 ms in viewport mode. Neither configuration
met the typing target. Keep the default editor. These samples measure
visible pixels on the virtual display and exclude physical scanout.

### E5.78 Native reader event attribution

Run the [accessibility harness](../sdk/check-editor-accessibility.py) on
the same optimized Linux build as E5.77, serially on a fresh private
GNOME seat per invocation. The event parser targets Orca 50 debug logs.

```sh
for trial in 1 2 3; do
  for mode in --viewport ''; do
    /usr/bin/python3 sdk/check-editor-accessibility.py target/redesign/qt-h \
      --mutter --orca --speech-pcm --reader-events $mode
  done
done
```

The test confirms all 521 characters and the starting caret at the end
of the freshly focused document. Ctrl+Home, Down, Down, Up, Up, Down and
Up must reach offsets 0, 22, 41, 22, 0, 22 and 0. For each movement the
test checks the focused AT-SPI entry, the corresponding Orca caret event,
the expected line in both speech channels before the next caret event,
nonzero PCM from private ALSA, and unchanged final file bytes. Each PCM
sample covers an interval and can contain other focus announcements.

Add `--immediate-home` to exercise focus acquisition without waiting for
the initial caret. In two of six diagnostic logs the reader already spoke
the opening line on focus, recorded position zero and explicitly skipped
the duplicate Home event. The check accepts this only for the opening
step with that focus evidence. Replay accepted all six logs and rejected
84 single-announcement omissions across seven steps and both channels.
A separate immediate-start default-editor run still lacked confirmed
opening speech despite the duplicate-event message. Keep that case open.
The earlier miss has no retained event trace to prove the same cause.
Private PCM cannot establish audible playback or pronunciation.

[Six completed runs](workspace-examples/native-reader-events.json) passed
with the starting caret confirmed, three per editor. All 42 observed
steps matched both channels. Each interval contained at least 35,778
nonzero PCM bytes. The first attempt at the last pair was interrupted
during GNOME setup. That incomplete run is excluded from the six.

On the later Linux formatted Page build (owner69), Orca queued Home before
it finished processing the focus event. Its confirmation of offset zero
followed the enqueue and preceded suppression of duplicate Home. The
harness now checks this interval, requiring matching output from both
channels before suppression. Immediate Home passed on formatted Page.
Three fresh source-editor runs with the owner71 editor-load-probe build
and `--viewport --mutter --orca --speech-pcm --reader-events --immediate-home`
also passed. Each had 40 caret samples with no missing offsets and seven
matched lines with nonzero private PCM. This explains the recorded Page
test failure. It does not establish the cause of the earlier untraced miss
or verify physical speakers.

#### Verifying which editor handled the route

The current shell opens Markdown in the Novel activity. Five runs requesting the viewport with the old Markdown fixture matched the expected announcements, but a separate instrumented repeat with that fixture never reached the virtual source layouter. These runs do not establish source viewport coverage. Earlier historical results without a path signal cannot settle which editor handled the route in a later shell.

`--viewport` now opens `Harbour.rs` and requires a signal from the active layouter. This signal is compiled only in the editor-load-probe build and requested only in the test environment. The harness rejects a fallback, including the Markdown negative control. `--formatted` opens `Harbour.md` and compares projected text with the marked-up disk bytes. Run the two modes separately on private seats. Use one Orca instance at a time.

```sh
for trial in 1 2 3 4 5; do
  /usr/bin/python3 sdk/check-editor-accessibility.py "$page_build" --formatted --mutter --orca --speech-pcm --reader-events --immediate-home
  /usr/bin/python3 sdk/check-editor-accessibility.py "$probe_build" --viewport --mutter --orca --speech-pcm --reader-events --immediate-home
done
```

[Observed event sequences](workspace-examples/native-reader-identity.json) cover five ordinary Page runs (`157df8357584`) and five instrumented source runs (`9176bb83e33a`). Both builds used Linux release mode with LTO disabled and 16 codegen units. The experiment recorded 200 Page and 224 source caret samples, all nonnegative. Orca and Speech Dispatcher matched all 70 expected visits with nonzero private PCM in each interval. The source opened at 521 before moving to zero. The test retains the sequence of observed focus, caret, suppression and matching fixture line numbers before checking the route. It stores neither raw audio nor other applications' speech. These results cannot reconstruct an original miss without a log or verify physical speakers.

On the same source build the initial X11 click hit Definition. Moving the click inside the source text restored focus. Xvfb then passed selection, edit, save and undo, late accessibility activation, Hebrew and Arabic hit testing, a queued click and insertion, an AccessKit run boundary and IBus Cangjie composition. Mutter passed the 521-character route and 24,890-character wrapped end edit. Private Sway required the local E5.52 tool path. Sway passed selection and the [Japanese preedit](workspace-examples/native-reader-source-preedit.png), cancellation, insertion and replacement, commit, save and undo checks. The test candidate rectangle was 140 × 21 at (289, 238) on that seat. Physical mixed-DPI candidate placement remains open.

### E5.79 First accessible caret

An entry can gain focus after TextEdit has laid out the document. When
egui omits the selection, the Linux accessibility adapter reports −1.
The document adapter now supplies a collapsed position from the stored
caret, or the normal end position for a new document. It counts characters
in the actual AccessKit children before splitting directional runs. The
adapter leaves native selections, editor state and focus untouched.

The regression `accessible_caret_survives_focus_requested_after_layout`
requests focus after layout and then checks a backward selection crossing
a long line and a Unicode newline boundary. For speech, repeat the E5.78
command with `target/redesign/qt-k` and `--immediate-home`. The optimized
Linux executable used the editor-load-probe feature with release LTO off
and 16 codegen units.

| Immediate Home | Sessions | Missing caret samples / total | Complete spoken routes |
| --- | ---: | ---: | ---: |
| Baseline, default | 1 | 1 / 40 | 1 |
| Baseline, viewport | 1 | 0 / 46 | 1 |
| Initial fix, default | 3 | 0 / 126 | 3 |
| Initial fix, viewport | 3 | 0 / 120 | 2 |
| Final, default | 3 | 0 / 138 | 3 |
| Final, viewport | 3 | 0 / 138 | 3 |

The first viewport run with the initial fix returned 521 three times and then 0.
Orca suppressed Home as a duplicate without a confirmed opening line.
Counting only valid positions would miss that failure. These observations
do not establish how often the speech race occurs. The earlier Windows
ZIP predates this change.

The initial fix also produced a duplicate startup event at 521 in one
settled viewport trial. A repeat passed. The fallback placed the cursor
after the last newline in its preceding row, while egui represented it at
column zero of the final empty row. The final version uses the latter
position. The regression now compares the exact AccessKit node and column
before and after focus in addition to the global character offset.

[Recorded runs and final executable hash](workspace-examples/first-caret.json).
All six final immediate-Home sessions confirmed 521 at the first sample
and the requested seven lines in sequence in both channels, with private
PCM and unchanged file bytes. The first four used an identical probe with
extra temporary debug logging. The last pair ran the checked-in harness.
Hardware audio and other desktop environments remain unverified.

### E5.80 Typing and pending frames

The [Linux editor harness](../sdk/measure-editor.py) accepts `--trace --pending`
for typing. It records the Vulkan adapter and counts earlier Bevy schedules
which reached Last before injection and whose render system had yet to
return. This measures CPU-side overlap. The GPU queue and actual scanout
are outside the measurement. The repaint histogram records locations of
explicit requests during the previous egui pass. An empty list can also
occur after a timer, an input event or an outstanding repaint.

Build an optimized Linux editor-load-probe as in E5.77. Run separately
on private Xvfb, adding the second line's model options for combined load.

```sh
python3 sdk/measure-editor.py target/redesign/qt-l --trace --pending --hz 60 --window-samples 1 --streams --mixed-prose --count 30
python3 sdk/measure-editor.py target/redesign/qt-l --trace --pending --hz 60 --window-samples 1 --streams --mixed-prose --count 30 --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf --in-process
```

[Run receipts](workspace-examples/e580/) identify each executable. The
control (l) retained the 100 ms interactive timer. The experiment (m)
restarted a 100 ms wake deadline after each interactive frame with the
500 ms idle fallback. Both used a discrete NVIDIA GeForce RTX 5080 with
Vulkan on a shared host. Rates are main schedules per second while
typing. Input-to-pixel p95 values are in milliseconds.

| Run in order | Schedules/s | Insert | Delete | Cached switch | Edits with prior frames / 60 |
| --- | ---: | ---: | ---: | ---: | ---: |
| streams-m | 28.70 | 71.87 | 68.56 | 77.58 | 23 |
| streams-l | 35.75 | 44.47 | 42.86 | 59.02 | 17 |
| load-l | 31.00 | 105.03 | 87.61 | 68.28 | 29 |
| load-m | 27.67 | 76.03 | 87.45 | 110.06 | 34 |
| verify-l, streams | 34.34 | 91.72 | 92.81 | 63.22 | 14 |

The combined control's median for zero, one and two earlier frames was
27.56, 44.07 and 82.18 ms respectively. Even the zero group missed 25 ms
p95. Both combined runs indexed 1,200 files and observed 33 and 24
generations during sampling. The paired runs verified 256 edits and 256
switches including warmups, eight save transitions and eight complete
streamed replies. The repeat control used a stricter check matching each
key's Last timestamp to the render trace. Replaying a pilot without each
of the three trace channels independently failed as expected.

The deadline reduced schedule frequency, but showed no consistent typing
benefit and missed 100 ms cached switching under combined load. The two
stream-only controls also varied widely. Reverted the timer change. Keep
the opt-in trace and investigate render service time under stable host
load before attributing these differences to scheduling.

### E5.81 Large source windows

The Linux viewport probe accepts documents through 1.25 MiB. Above 512 KiB,
it requires at most 32,768 lines and at most 8,192 bytes per line. The
editor caches that eligibility check by revision. For eligible source over
256 KiB, one worker parses the revision and walks a 64 KiB page around the
top visible block with 32 KiB extra on either side. It keeps complete tokens
at original UTF-8 offsets, including comments that began before this page.
Nearby pages can reuse overlapping colours while a new result is pending.
A distant jump may initially show plain text. A changed revision invalidates
the old result immediately. Two recent revisions can retain trees and source.
Each parse and page walk has its own cooperative 250 ms budget. Exceeding
a budget or the 16,384 span limit leaves plain text.

Reproduce with an isolated Linux Xvfb display and the optimized probe build.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --locked --release -j5 -p qt-app -p qt-cli --features qt-app/editor-load-probe
python3 sdk/check-editor-large-source.py target/release/qt target/e581
python3 sdk/check-editor-large-source.py target/release/qt --control
```

The [recorded run](workspace-examples/large-source-window.json) used a
1,117,258-byte Rust file with Unicode comments. The check polls for both
keyword and number colours in the first and last function declarations on
the fixed 1320 × 880 display. Opening took 863 ms including scripted palette
entry. Ctrl+End took 452 ms to show the last declaration in colour and
Ctrl+Home took 402 ms to show the first again, including animated scrolling
and up to 50 ms polling intervals. The test verified a single appended
space on disk, then exact original bytes after Undo and Save. Three parses
covered opening, editing and undoing. Scrolling reused the tree. Widget
work took 10.987 ms for the edit and 9.096 ms for Undo. These timings
exclude presentation. Peak RSS for the entire desktop reached 971,972 KiB.

The [ordinary editor control](workspace-examples/large-source-control.json)
used identical source bytes and the same binary. It verified edit, undo,
both saves and zero page or full syntax requests. Its widget samples were
12.098 and 14.539 ms, and peak RSS was 853,756 KiB. The control uses fixed
waits because the declaration has no colours to detect. Do not compare
navigation latency from those waits. The roughly 115 MiB higher peak in
the probe warrants investigation before enabling it by default.

One pair establishes behaviour only. The global galley still holds glyphs
for the whole document, and edits can still copy, scan and parse full text.
The ordinary desktop retains its existing 256 KiB syntax limit. Keep
E5.48 open pending memory and latency comparisons and wider input checks.

### E5.82 Script worker allocation enforcement

The Rhai process keeps the same standard-input protocol. Its serving loop
now accepts a reader and writer so the test can inspect the very first read
in a disposable process. Before supplying any guest bytes, the reader
requests capacity for 1 GiB plus one byte using a fallible byte vector.
The test requires refusal, then reserves 4 KiB, writes and reads a small
sentinel and returns EOF. It never initializes a large region. The parent
requires a successful child exit and the sentinel from the end of the test,
so an allocation abort or a test filter that selected nothing cannot pass.

```sh
cargo test --locked -p qt-extensions --lib -- \
  script_worker_refuses_oversized_allocation_before_reading_guest_input \
  worker_caps_are_local_and_respect_inherited_limits \
  worker_job_is_applied_in_child \
  budget_is_process_local_and_bounds_churn \
  stalled_worker_is_reaped_on_timeout_or_cancellation --test-threads=1
```

The probe runs on 64-bit Linux, Windows and macOS. The other filters select
platform-specific controls. Linux limits address space, Windows limits
process commit in a job, and macOS charges cumulative requests to the Rust
allocator. The later native address-space test below covers mappings independently of the allocator.

Linux passed the allocation probe, inherited ceilings, heap accounting and
stalled-child tests in the full locked suite. On dell the original SSH
connection ended during compilation. The remote Cargo and rustc processes
were still running. After they finished, the newly produced x64 MSVC
release test binary (SHA-256
`228b48709242c4b9a6a0f818e36b392bd044923c27b35975330aba26cebdb6ae`)
passed the script allocation probe, job membership and kernel limits, and
stalled-child cleanup. The direct test run reported three passes and 96
filtered tests. No count was inferred from the interrupted build session.

Both remote inputs matched the local script_worker.rs SHA-256
`f590d51f0b9bf2c40792086a0451c42455c3e331f6c494e4d5a7d9f3b4158c18`.
The MacBook completed the job while disconnected. On reconnection the
native arm64 macOS 26.6.2 log and exit status confirmed four passes, zero
failures and 100 filtered tests. The first-read probe, inherited ceilings,
heap churn and stalled-worker cleanup all ran. The three worker source
files in that archive matched the checkout at the time of the allocator test.
Local evidence is in `target/e582-limits/mac-result.log` and `mac.log`.

#### Native address space check

The Mac worker now applies two independent limits before reading the guest request. The Rust allocator charges cumulative allocation requests. The operating system limits virtual address space.
[XNU's resource handler](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_resource.c#L1560)
delegates address-space limits to the
[VM map](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/vm/vm_map.c#L20811).
The
[isolated probe](../sdk/check-macos-worker-limit.c) measures the initial
virtual map, adds 64 MiB and checks that a 96 MiB reservation fails with
ENOMEM while a 1 MiB reservation succeeds. Neither mapping is touched.
Run on a clean Mac with the developer command line tools installed.

```sh
(
  set -eu
  work=$(mktemp -d)
  trap 'rm -f "$work/probe" && rmdir "$work"' EXIT
  clang -Wall -Wextra -Werror sdk/check-macos-worker-limit.c -o "$work/probe"
  "$work/probe"
)
```

On arm64 macOS 26.6.2 the probe measured 445,746,839,552 bytes before
the limit. Both soft and hard limits read back as 445,813,948,416.
The 96 MiB mapping failed with ENOMEM and the 1 MiB mapping succeeded.
These figures include reserved virtual ranges and do not measure resident
memory. See `target/p5-rc/owner277/probe.log`.

Both Rust worker entry points apply the smaller of the inherited soft
limit and the initial virtual map plus 1 GiB. The worker lowers the hard
limit at the same time. A failed task inspection or limit installation
stops the worker. The initial map is measured before processing guest input.
Linux keeps its absolute 1 GiB ceiling. The first-read Rust allocation probe
now continues with a real Rhai call returning 42. The separate kinematics
test runs the compiled Wasm component via the worker and checks for 5.0.
Both positive requests passed on Linux and arm64 macOS 26.6.2. The native
worker test also rejected the 1 GiB plus 64 MiB mapping and accepted a 1 MiB
mapping with the normal and stricter inherited ceilings. The worker, stalled
child, Rhai, allocator and compiled kinematics tests each ran by exact name
with one pass and zero ignored cases.

The Mac used an offline two-crate test workspace. Its 451 lock entries all
matched the original versions and checksums. The archive SHA-256 was
`efbf9b76a896da14b124c35449bfefd0db0d9415a6d4310acf8ce4d3401a8f97`.
The script, component and allocator source hashes matched the checkout.
This archive preceded an unrelated local-model supervisor edit. It does
not qualify the desktop or installer. See `target/p5-rc/owner287-Mac/mac-result.log`.
The optional component test requires the componentized kinematics binary,
as prepared by `sdk/check-wasm-limits.sh`.

The Windows x64 worker rerun on dell used the cached E5 workspace with
the same component and script worker sources (SHA-256 prefixes 147af723
and 5458479c). The child job check, stalled worker cleanup and real Rhai
first-read allocation check passed, three of three with none ignored.
The Rhai call returned 42 after the oversized allocation was refused.
MSVC reported LNK4099 for missing CRT debug symbols. Results and input hashes
are in `target/p5-rc/owner-e5-win/`. These checks qualify worker containment
only. They do not exercise the packaged desktop or installer.

### E5.83 Large source memory attribution

The [nine completed samples](workspace-examples/large-source-memory.json)
come from one Linux Vulkan binary with the E5.81 release options. Each
fresh process used the same 1,117,258-byte Rust fixture, a private 1320 × 880
Xvfb display, a page jump to the end, space insertion, Save, Undo, Save and
return to the beginning. The harness checked exact file bytes after both
saves. The diagnostic trace identified the active path on every large
document frame. Only the paged variant requested syntax, with three parses
and verified declaration colours. One earlier paged attempt timed out at
the last declaration. Its failure is recorded separately and the repeat
passed. The original attempt lacked a failure screenshot. The harness now
retains a screenshot and editor log on colour timeout when given an output
directory.

Run each command once per round, rotating the first mode each round through
ordinary, viewport, paged. For example for round 1:

```sh
python3 sdk/check-editor-large-source.py target/release/qt target/ordinary --memory --control
python3 sdk/check-editor-large-source.py target/release/qt target/viewport --memory --no-pages
python3 sdk/check-editor-large-source.py target/release/qt target/paged --memory
```

Median process memory in MiB across three runs per mode. The first four
columns subtract each process's startup RSS before taking the median.
Peak is the absolute process high-water mark. Samples use minimum elapsed
times of 3 seconds from starting the palette action, 2.1 seconds per jump
and 1.6 seconds per edit. They include the whole desktop and allocator
retention. These are memory measurements, not input latency results.

| Mode | Open | End | Edited | Undo | Peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ordinary | 213.0 | 214.5 | 223.3 | 227.0 | 833.5 |
| Viewport without syntax | 289.9 | 291.8 | 299.9 | 300.0 | 907.4 |
| Viewport with syntax pages | 321.5 | 323.4 | 328.2 | 335.4 | 941.1 |

At opening, enabling the viewport alone added 76.9 MiB. Enabling syntax
pages added a further 31.6 MiB. Keep the ordinary editor as default.
Investigate the overlap between egui's shaped text cache and the viewport's
mesh-free row copies first. These differences isolate a rendering path,
not individual allocations. Account for glyphs, meshes and cached layouts
before changing how selection and hit testing use those rows.

### E5.84 Viewport measurement

Repeat the E5.83 command matrix with the same release flags and fixture.
[Measurement samples](workspace-examples/large-source-measurement.json)
include the executable digest and nine completed runs. The experimental
viewport measures offscreen paragraphs through epaint 0.36.2 layout with
the current font atlas, using the same syntax job as visible text. It
strips meshes in place when possible. Visible text still uses egui's cached
layout. The retention test checks the cache on 1,024 distinct paragraphs,
including syntax and a distant jump.

Median peak process RSS in MiB was 845.6 ordinary, 725.9 viewport and
812.4 paged. The paged run added 109.7 MiB above startup on open, 183.1
at End, 189.5 on edit, 196.6 on undo and 195.2 on Home. Paged edit and
undo widget medians were 9.15 and 7.66 ms. First colour, End and Home
took 813, 402 and 353 ms including harness waits. The extra 73.4 MiB
on jumping warranted a separate check of retained styled blocks.

### E5.85 Syntax page retention

[Eviction samples](workspace-examples/large-source-eviction.json) use the same
commands and three rotations. A pending edit can reuse prior styles. After
a nonempty syntax window arrives, blocks outside it discard obsolete
alternate geometry. The new test checks retained indices through pending,
distant and return frames, including the restored mesh and document bounds.

| Median MiB | Open | End | Edited | Undo | Home | Peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Ordinary | 213.1 | 214.2 | 223.8 | 226.2 | 227.8 | 833.5 |
| Viewport | 96.8 | 99.9 | 108.6 | 108.9 | 108.7 | 715.7 |
| Paged | 110.2 | 112.6 | 119.2 | 128.3 | 137.3 | 742.2 |

Peak is absolute process RSS, other columns subtract startup. All nine
runs completed. Paged edit and undo widget medians were 9.97 and 7.88 ms.
First colour, End and Home took 813, 402 and 403 ms. Home slowed by one
50 ms sampling interval. Three observations per mode cannot establish
tail latency or long-session retention. The ordinary editor remains default.

### E5.86 Repeated large source navigation

Use the same optimized Linux build settings as E5.81. Run the following
on a private 60 Hz Xvfb display created by the harness. The ordinary
editor has no colour at this size. The other two modes use the experimental
viewport, with syntax off and on respectively.

```sh
for mode in --control --no-pages ''; do
    python3 sdk/check-editor-large-source.py "$binary" --memory --trips 24 $mode
done
```

The fixture is 1,117,258 bytes. Capture two distinct 170 × 16 strips of
the actual first and last declarations away from the caret. After edit,
save, undo and save, time each Ctrl+End and Ctrl+Home from key injection
until the destination matches its reference pixels. Sample approximately
every 2 ms. Confirm the match persists and the other endpoint is gone
150 ms later. Check the last syntax window for each jump and sample the
process RSS. Require unchanged final file bytes. The earlier checker
assumed one window per jump and failed after all 48 paints. The actual
animation legitimately requests intermediate pages, so retain the full
trace and check each landing instead. Only the initial opening, edit and
undo may parse the document.

This measures a warm programmatic jump, including animation and display
polling. It does not measure wheel latency, physical presentation or typing.
Each p95 is the 23rd sorted value from one sequence of 24 in that direction.
Builds and tests were running during parts of this experiment. Compare the
scale of the differences, not small changes in individual percentiles.

### E5.87 and E5.88 Large source page changes

[Raw samples and build hashes](workspace-examples/large-source-navigation.json)
cover 336 measured jumps. RSS columns are absolute MiB after returning
Home. The p95 values are milliseconds to the reference pixels.

| Build and mode | End | Home | Syntax windows | First RSS | Last RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| E5.86 ordinary | 423.63 | 459.43 | 0 | 843.3 | 843.7 |
| E5.86 viewport | 352.42 | 350.81 | 0 | 723.6 | 727.3 |
| E5.86 paged | 311.49 | 278.14 | 474 | 747.9 | 753.5 |
| E5.87 paged | 371.48 | 341.18 | 483 | 717.5 | 722.6 |
| E5.88 ordinary | 99.80 | 80.58 | 0 | 838.3 | 838.4 |
| E5.88 viewport | 100.46 | 100.54 | 0 | 712.4 | 715.9 |
| E5.88 paged | 90.55 | 98.91 | 53 | 721.3 | 723.3 |

E5.87 reuses geometry when only whole paragraphs change colour. epaint
shapes them independently. Partial lines and right-to-left script still
use separate layouts. This reduced paged peak RSS from 753.5 to 722.6
MiB but the animated jumps were slower in this trial. E5.88 retains
that memory change and disables scroll-to-rect animation for source
documents above the normal syntax limit. The 53 results include the
five warm-up windows. Each of the 48 timed jumps needed just one.
All paged runs used three parses each. No source bytes changed on disk
after undo. In three separate E5.88 runs, substitute `--selection --trips 1`
for `--memory --trips 24` to check wheel movement in both directions,
Ctrl+Shift+End, replacement of the entire source with one character,
save, undo and exact restoration on disk. All three passed.

### First paint during writing and concurrent streams

On the Linux Xvfb desktop the formatted page previously painted a plain
heading on mutation, followed by the correct styled heading. A 120 × 78
pixel strip away from the caret showed an intermediate state on 28 of
28 debug edits. Reusing the checked projection for layout and committing
against the last mutation offset brought that to zero in the same debug
workload. A batched arrow key after a repeated letter had also exposed a
source diff error at the end of bold text. The test now distinguishes
`**aaa**a` from `**aa**aa` and checks undo.

The [optimized run](workspace-examples/writer-page-timings.json) used the
same binary for both modes, SHA-256
`1c3899a30a8a3589bedf92e99c40e648a47baa712fd91545d9d927d9a32dc9ab`.
This was the Linux x86-64 editor-load-probe build on a 60 Hz private Xvfb
display, Vulkan, RTX 5080. The production editor handled the 98,733-byte
handover. Two local SSE replies ran concurrently. Both replies matched
their persisted text and two saves per mode matched the expected bytes.

| Mode | Insert p95 ms | Delete p95 ms | Project switch p95 ms | Sampled peak RSS MiB | Render returns/s while typing | Intermediate edits |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Page | 47.37 | 48.20 | 49.77 | 706.3 | 60.11 | 0 / 64 |
| Markdown | 43.52 | 47.08 | 48.31 | 712.7 | 60.29 | 0 / 64 |

Each p95 covers 30 inserts, 30 deletes or 60 project switches after warmup.
The intermediate count includes warmups and only records states visible to
the polling probe. Linux process RSS was sampled before each input. Render
returns count Bevy render-system completions. Display presentation and GPU
completion can differ. This single run met the historical 50 ms typing
comparison. Repetition, physical displays and concurrent local generation
remain separate qualifications.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --locked --release -j4 -p qt-app --features editor-load-probe
python3 sdk/measure-editor.py target/release/qt --streams --trace --pending --count 30 --formatted
python3 sdk/measure-editor.py target/release/qt --streams --trace --pending --count 30
```

### E5.48 Styled Rust desktop comparison

The [paired samples](workspace-examples/editor-styled-rust.json) use a single
optimized Linux binary with the viewport feature compiled in, identified by
SHA-256 in the data. The run order was default, viewport, viewport, default.
Each launched a separate private 60 Hz Xvfb desktop using Vulkan. Both
93,369-byte Rust files had 2,601 functions. Each run checked two syntax colours,
a saved edit, its Undo and the final bytes of both files.

The probe timed input to the first sampled pixels matching a predetermined
region of the editor. Samples include event delivery, rendering and capture.
The wheel measurement waits for the *settled* reference row. It includes
smooth scrolling and says little about when the first motion appeared.
This test does not time physical display presentation. Tab switching uses
two open documents in one project. The initial palette search is excluded.

Each cell gives median and nearest-rank p95 milliseconds over 20 samples.
The first insertion in each run took 345–360 ms and is included. With only
two runs per mode, these two delays dominate the insertion p95.

| Operation | Default | Viewport |
| --- | ---: | ---: |
| Insert | 88.43 / 359.08 | 80.53 / 345.31 |
| Backspace | 85.48 / 105.69 | 74.03 / 83.38 |
| Wheel down | 253.76 / 271.72 | 252.16 / 263.37 |
| Wheel up | 253.89 / 263.10 | 253.58 / 262.41 |
| Switch to Other | 39.91 / 46.77 | 37.93 / 45.34 |
| Return to Beacon | 39.70 / 46.81 | 42.57 / 50.26 |

Keep the standard editor. Median typing improved in this sample, switching
results were mixed and both missed the 25 ms typing target. The earlier
E5.48a–d tests cover Markdown and widget behaviour. The native composition,
offscreen selection, navigation and accessibility checks below their respective
headings remain part of the decision. This experiment still constructs
whole-document geometry. The feature build, eligible file size and process switch identify the intended rendering path. The probe did not log a per-frame branch for these sub-512 KiB files. It does not qualify a fully virtual editor or a
release change to the default.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --locked --release -j4 -p qt-app --features editor-load-probe
python3 sdk/measure-styled-editor.py target/release/qt target/styled-rust --rounds 2 --count 10
```

### Unsaved Rust navigation on the packaged desktop

The fixture uses a local Cargo library and rust-analyzer 1.98.1. It opens
`src/a.rs`, moves below the first screen and types `beacon();` on line 93.
The file on disk has no call at that location. Shift+F12 should find the
import, the unsaved call and the declaration. F12 and the reviewed result
should open `src/b.rs`. Back should restore the live source and the caret
at the end of the name. The fixture checks the adjacent character by
selection and copy, the full buffer and every original Rust file on disk.

The [original result list](workspace-examples/source-lookup/clipped.png)
on Linux package `90c4f6e1b322` contained all three references, but expanding
the results above the editor pushed the call below its lower edge. The
caret and draft still returned after visiting the definition. QT now tracks the
previous source viewport. When a lookup shortens the same focused viewport,
the editor reveals a previously visible caret just enough to keep it in view.
It skips the adjustment after a scroll, a document switch or loss of focus.

On the same optimized [probe executable](workspace-examples/source-lookup/viewport.json)
with the viewport enabled and [with it disabled](workspace-examples/source-lookup/default.json),
the [updated result list](workspace-examples/source-lookup/visible.png)
kept the unsaved call visible. The checker sampled source rows separately
from the result labels, verified both syntax colours and checked the restored
buffer and selection. The probe package adds only the desktop
`editor-load-probe` feature to the release command in
[the Linux package comparison](audit-e0.md#reproducing-the-working-indicator-comparison).
The fixture uses a private display, a temporary Cargo library and offline
dependency resolution. Make the matching rust-analyzer and its Rust libraries
available on PATH and LD_LIBRARY_PATH before running the checks.

```sh
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py \
  "$probe" "$out/viewport" --viewport --require-visible
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py \
  "$probe" "$out/default" --require-visible
```

This run exercises definition and references on a scrolling 94-line file.
It does not qualify completions, diagnostics, remote projects or combined
language-server and streaming load. The experimental viewport remains opt-in.

The [production executable](workspace-examples/source-lookup/product.json)
also passed the visible-call check without the experimental feature. The
Debian packages had SHA-256 `35f1dfe5fdb56a4996768f206c98ae5c923a693ec7f5235fed55f05d76f8794a`
for production and `3318577fb960e9815aaeb5d6719a44c18d57320c4e2e0774e774285a368a2b54`
for the probe. Each extracted executable matched its build output. The two
packages share the same CLI.

The [manual scroll check](workspace-examples/source-lookup/scroll.json)
added `--scroll-away` to the viewport run. After Back it moved the wheel
eight notches without moving the caret, then repeated Shift+F12.
At least five numbered source lines remained in common across both views
and the call stayed offscreen. Earlier OCR attempts misread the leading
zero of the numbered comments. The checker compares the remaining digits
within the known 000–089 range. This establishes continued view of the
same passage of code, not pixel-identical scrolling on every display.

### Rust editing and navigation under two streams

The packaged editor evaluation used the same Rust library, 60 Hz private X11
display, RTX 5080 and rust-analyzer 1.98.1 as the unsaved navigation case.
Two loopback conversations each sent one fragment about every 50 ms.
The harness inserted and deleted a letter immediately after the unsaved
`beacon` identifier and watched the trailing punctuation move, excluding
both caret positions. It checked the full source after navigation. The
[reference list and live draft](workspace-examples/rust-streams/references.png)
show the call at line 93 with both conversations active.

Each complete run checked 26 pairs after calibration. Median and nearest-rank
p95 times below exclude the first two pairs. The return rate counts Bevy
render-system returns during typing, including warmup. Each linked record
contains raw timings, stage summaries, binary hash, driver and stream counts.

| In run order | Insert median / p95 ms | Delete median / p95 ms | Returns/s | Fragments while typing |
| --- | ---: | ---: | ---: | ---: |
| [Production](workspace-examples/rust-streams/production1.json) | 22.65 / 45.98 | 23.24 / 48.34 | 40.35 | 165 and 164 |
| [Viewport, incomplete](workspace-examples/rust-streams/timeout.txt) | — | Backspace timeout | — | — |
| [Viewport](workspace-examples/rust-streams/viewport3.json) | 21.62 / 43.99 | 22.78 / 35.82 | 41.35 | 162 and 162 |
| [Viewport](workspace-examples/rust-streams/viewport4.json) | 67.93 / 132.78 | 46.95 / 173.06 | 28.20 | 210 and 210 |
| [Production](workspace-examples/rust-streams/production3.json) | 22.15 / 35.81 | 23.07 / 43.69 | 40.45 | 162 and 163 |

All four completed runs verified the unsaved reference, definition, Back,
caret, full draft, syntax colours and original disk bytes. Both streams
continued during navigation and eight saved replies matched their expected
contents. Only the keystrokes were timed. The lookup commands ran during
the same streams, after the typing samples. The probe contained the viewport
feature, received the opt-in flag and opened an eligible 94-line document.
There was no additional per-frame branch instrumentation on this small file.

One viewport trial did not observe the expected punctuation within two
seconds of Backspace. Bevy observed a key press at 189779737880 µs. The
last returned render took 927.93 ms and belonged to the preceding schedule.
The log ends before the new key's render return. We cannot distinguish a
missed edit from a delayed frame in that trial. The rerun
kept the original timeout. [Board samples](workspace-examples/rust-streams/board.csv)
show shared GPU load at run boundaries only. They cannot explain individual
outliers. These X11 observations measure neither physical scanout nor a
dedicated workstation. No run met 25 ms p95 in both directions.

**Decision.** Keep the existing production editor and the opt-in viewport.
The viewport was competitive on one completed run, but its other run and
the timeout give no reliable basis for switching. Keep wider latency and
input-loss qualification open. This evaluation covers definitions and
references. It makes no claim about diagnostics or completion.

Use the extracted packages from the unsaved Rust navigation check and the
same Cargo, PATH and Rust library settings. Run one invocation at a time.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py \
  "$product" "$out/production" --streams --require-visible
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py \
  "$probe" "$out/viewport" --streams --require-visible --viewport
```

#### Diagnosing slow edits

The streaming Rust harness now fails an edit even if the first matching
sample returns after two seconds during a stalled screen read. After a
miss it sends no further keys and observes the same punctuation until it
matches or five seconds have elapsed since the original key. The resulting
`edit-timeout.json` records the trial, key, monotonic press time, observed
pixel state and fragment counts. A late observation still fails. An
unresolved observation alone cannot prove input loss. Use an empty output
directory per run to keep a prior success or timeout out of the evidence.

Controlled samples covered an exact two-second match, a first matching
read at 2.1 seconds, a delayed change after an initial miss and an
unresolved mismatch. The original incomplete run predates this diagnostic.

The [viewport repeat](workspace-examples/rust-streams/viewport5.json)
measured insertion and deletion p95 of 42.07 and 43.25 ms. The
[production repeat](workspace-examples/rust-streams/production5.json)
measured 38.67 and 33.83 ms. Each passed all 52 measured and warmup
edits, both complete stream histories and the full unsaved navigation
check. These two repeats exercised the deadline change. Subsequent
fixture checks verified refusal of reused output and excluded stream
events after the measurement window from the freshness check.

#### Matching edits to document changes

The [earlier failed run](workspace-examples/rust-streams/missed-key-stages.txt) recorded 59 keyboard passes, 58 keyboard render returns and 32 changed widget passes. The final key reached Bevy's input schedule at 189779737880 µs. The trace ends without a corresponding widget change or render return. This narrows the gap to the period after dispatch. The trace cannot establish whether Backspace eventually changed the buffer.

On Linux, the optional trace records a monotonic timestamp when the document revision at the end of the editor widget pass differs from its starting revision. It logs no text, names, keys or revision IDs. The benchmark requires one such marker between each key and its first matching pixel sample. A marker is evidence of a changed buffer. It does not measure a save or the time a monitor displayed the result.

| Optimized Linux build | Insert p95 | Delete p95 | Key to changed document p95 | Changed document to pixels p95 |
| --- | ---: | ---: | ---: | ---: |
| [Default 0d866977f494](workspace-examples/rust-streams/default-revisions.json) | 40.58 ms | 91.46 ms | 9.58 ms | 60.52 ms |
| [Viewport 506746283aa9](workspace-examples/rust-streams/viewport-revisions.json) | 36.42 ms | 37.98 ms | 13.91 ms | 33.95 ms |

Each build matched 52 key windows in a private Xvfb session with two active loopback replies. Summary statistics exclude the four warmups. Insert and delete use separate distributions. The two stage columns pool both operations. Percentiles do not add. Both runs verified visible syntax, references, definition, Back, draft, caret, unchanged disk bytes and both complete replies. The viewport run also confirmed actual entry to its layout path. Neither run met the 25 ms screen target.

Two deliberately failing controls used the same viewport binary. [Delaying the first read](workspace-examples/rust-streams/late-read.json) by 2.2 s after sending the key showed a changed document at 18.801 ms, render return at 62.617 ms and expected pixels at 2200.437 ms. [Withholding the first measured key](workspace-examples/rust-streams/no-key.json) produced no input, mutation or render markers for that key and unchanged pixels after five seconds. The observer failed both controls without resending the key. Synthetic intervals also rejected missing, extra, duplicated and out-of-window changes.

Use separate empty destinations and the Rust analyzer environment described above. Add the editor-load-probe feature to the second build.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py "$QT" target/rust-default --require-visible --streams --trace-edits
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-editor-unsaved-rust.py "$PROBE" target/rust-viewport --require-visible --streams --trace-edits --viewport
```

#### Requesting syntax during the edited frame

QT now submits the current revision to the existing syntax worker at the end of an edited source widget pass. Previously the next pass started the work. The worker still permits only one outstanding parse. Existing revision checks discard stale results. Writing and files above the full-source highlight limit skip this new request.

The [eight runs](workspace-examples/rust-streams/syntax-schedule.json) used the command above with the viewport confirmed on Linux, two streaming replies and the same unsaved Rust source. The control was 506746283aa9. The earlier request was 5df514affbd2. The order was reversed for the last two pairs. A terminated third trial stopped at the file picker and was rerun in a fresh directory. All completed runs matched each of 52 keys to an editor change within its Bevy input schedule, verified syntax and navigation and checked the complete unsaved buffer. All 16 replies completed.

| Run | Insert p95 ms | Delete p95 ms | Revision p95 ms | Revision to pixels p95 ms | Render returns | Syntax requests sharing the context repaint |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Trial 1 | 100.14 | 106.30 | 32.68 | 75.55 | 285 | 52/52 |
| Control 1 | 113.29 | 101.96 | 33.53 | 79.51 | 313 | 0/52 |
| Trial 2 | 47.97 | 41.76 | 14.47 | 40.03 | 294 | 52/52 |
| Control 2 | 101.62 | 97.65 | 35.64 | 76.95 | 306 | 0/52 |
| Control 3 | 110.51 | 77.82 | 31.02 | 75.54 | 312 | 0/52 |
| Trial 3b | 42.55 | 41.72 | 11.69 | 40.76 | 289 | 52/52 |
| Control 4 | 114.09 | 111.42 | 35.09 | 79.00 | 332 | 0/52 |
| Trial 4 | 47.68 | 42.46 | 14.93 | 39.14 | 291 | 52/52 |

Keep the earlier request. Both repaint sources appeared together for 208 of 208 trial edits. The four trials recorded 1,159 render returns for the same number of edits as the controls' 1,263. Durations varied with shared host load. Counts per edit support the scheduling change. They do not establish a particular frame rate or energy reduction. Deletion p95 increased by 4.34 ms in the first pair. A separate [default editor run](workspace-examples/rust-streams/syntax-default.json) on 97cd54e9f8c1 passed the same navigation and buffer checks, with insertion and deletion p95 at 47.53 and 67.45 ms. The 25 ms goal remains open.
