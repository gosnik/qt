# E0 audit

The first table covers the ten E0 baseline requirements. The follow-up covers interleaved editor milestones. IDs below are from
implementation-register.jsonl. Both target/p5-rc/rc-test.log and
target/p5-final/rc-test.log contain the named passing tests. These are existing
logs, not a new test run. The register's Pending/Fresh audit pending fields
are stale bookkeeping and do not describe the implementation.

| ID | Evidence and limits |
| --- | --- |
| 4eb832b3fe74 | Ownership table in docs/workspace-engine-e0.md; qt-core documents.rs/editor_files.rs, qt-app files.rs/layouts.rs, qt-runtime runtime.rs/thread_hosts.rs and core engine.rs/decisions.rs separate document, conversation, review, extension and presentation state. Presentation owns widget selection and undo. |
| fc795b1b7494 | qt-core documents.rs Documents/Document/Save, EditorFiles. documents::tests::{stale_edits_and_reads_cannot_cross_project_or_session_boundaries,save_acknowledgement_preserves_edits_and_invalidates_old_disk_reads,wrong_project_and_external_changes_refuse_writes_without_losing_text} pass. |
| 4b47cdef7c13 | qt-app files.rs EditorBuffer and files/find.rs Replace all use document edits. files.rs replace_all unit test passes; the North/South dock/undo journey is historical PLAN evidence, not rerun by these logs. |
| e4372dc90edf | files::tests::repeated_opens_refresh_clean_buffers_and_ignore_superseded_reads passes; Files::apply rejects superseded loads and Document::observe_disk guards disk revisions and conflicts. The Xvfb external-edit check is historical PLAN evidence. |
| 9bcf8551fd60 | layouts.rs Pane::Missing and unknown_panes_round_trip_without_losing_layout pass. The specific Show editor dirty-draft Xvfb journey is recorded in PLAN, not covered by the serialization test alone. |
| e6c3b412fbb1 | docs/workspace-engine-e0.md First editor measurements records 20 Linux debug Vulkan insertions per file, median/p95 and noncomparable GPUI workload. Historical measurement, not reproduced by suite. |
| ad91c1bb76f8 | Same document, Optimized editor results, records first-open, wheel, instrumented and synchronous widget timings with distinct measurement boundaries. Historical optimized profiling, not suite evidence. |
| 6c5441799c67 | Same document, Input and accessibility, records keyboard, IME regression, AT-SPI discovery, mixed text, reduced motion and X11 scaling; files::viewport::tests::global_selection_ime_commit_and_undo and mixed_direction_accesskit_and_selection_follow_source_offsets pass. Native hardware/platform qualification and production TextEdit performance remain open. |
| df2ce7cb5470 | qt-app viewport.rs and viewport/world.rs; high_dpi_target_sleeps_resizes_and_releases_on_hide, unproject_uses_logical_pointer_units_at_fractional_and_capped_sizes, panning_a_world_updates_its_camera_without_replacing_geometry, hidden_world_target_releases_camera_mesh_and_image pass. docs/workspace-engine-e0.md Spatial view records interactive switching and separate XDamage observations. Whole-window redraw remains frequent. |
| 57787440e5cc | E0 decision and E1 entry in docs/workspace-engine-e0.md records Bevy/egui_dock and host graph decision and provisional TextEdit. This is a design decision, supported by the viewport lifecycle tests and measurements above. |

## Material gaps

The E0 decision is a feasibility result. The historical interactive journeys
and timing samples are not rerun by the workspace tests. No new physical
mixed-DPI, native platform assistive technology or display latency evidence
was collected. TextEdit is provisional, its latency target was not reliably
met, and full virtualization and native input/accessibility qualification
remain separate production work. Camera sleep does not establish shell idle
power or whole-window redraw cadence.

## Production checks carried forward

The following are the remaining register IDs in the E0 section. The evidence
references are historical sections of [the E0 record](workspace-engine-e0.md)
and current implementation landmarks. Passing default suite tests do not
repeat native desktop trials or benchmarks. Ignored font-dependent tests
require the documented system fonts.

| ID | Evidence |
| --- | --- |
| 46338ffc73b2 | E5.49 logical text. files/logical.rs and logical/access.rs map source offsets into AccessKit; mixed_direction_accesskit_and_selection_follow_source_offsets passes. Private AT-SPI evidence in E5.49. |
| febf16edd04a | E5.50 X11 IBus evidence. files.rs IME adapter; ime_preedit_is_transient_and_commit_updates_the_document_once passes. Native IME session is separate. |
| db57b52d9519 | E5.51 private Orca navigation and speech logs; logical/access.rs exposes source text. Physical listening remains separate. |
| 4cf97da591df | E5.52 nested Sway native Wayland verification, sdk/qt_wayland.py and sdk/check-editor-accessibility.py. Native surface evidence is historical. |
| f1e969d570ea | E5.62 GNOME shortcut checks; files/input_order.rs preserves key event ordering and modifiers. |
| 2ad73e1d3c2e | E5.61 private GNOME Orca focus and navigation checks. main.rs forwards native accessibility actions to egui. |
| 97f093cd36c1 | main.rs accessibility_actions/accessibility_output, native focus and activation evidence under E5.61. |
| 18d86fd49c22 | E5.53 native input-method-v2 protocol via sdk/wayland-ime.c. Preedit, cancellation and committed text checked on private compositor. |
| 2b14c61a4d71 | E5.54 selected composition on Wayland; files/viewport.rs global_selection_ime_commit_and_undo and files/syntax.rs ime_replaces_a_highlighted_selection_without_reusing_invalid_ranges pass. |
| 8952f900673d | E5.55 files/syntax.rs caches live revisions; tab_return_during_parse_and_stale_completion_preserve_live_styles and late_page_after_same_length_edit_is_discarded pass. |
| a97086899e25 | E5.63 files/logical.rs and files/viewport.rs implement shaped hit/selection mapping. Mixed-direction widget tests need the specified system fonts; desktop evidence is in E5.63. |
| 1cf5070b83f8 | E5.64 files/input_order.rs and files/viewport.rs; click_then_text_in_one_frame_inserts_once_at_the_hit passes. Reversed-word variant ignored without fonts. |
| 26645e52811f | E5.65 logical navigation and viewport visual arrows. partial_selection_can_cross_multiple_direction_changes passes; visual_arrows_traverse_a_word_and_replace_a_batched_selection requires fonts. |
| b9516626b2d8 | E5.66 optimized mixed-script typing/scrolling measurements in E0 record; files/viewport.rs and files/logical.rs. Timing is widget cost, not desktop latency. |
| 42b4ee8900c6 | E5.67 logical/access.rs directional runs and AT-SPI bounds; mixed_direction_accesskit_and_selection_follow_source_offsets passes. |
| 16dc021c8c40 | Open. E5.67 covers verified reversed words, with long chunks, ligatures, combining marks, disjoint selections and soft wraps still requiring qualification. |
| f73b120e78bc | E5.68 native X11/GNOME continuous selection offsets and save/undo; partial_selection_can_cross_multiple_direction_changes passes. |
| 07d8768950bf | E5.69 viewport directional cache and rebasing. offscreen_direction_ranges_rebase_across_empty_lines_and_equal_byte_edits is font-dependent and ignored in default suite. |
| 8f98c50fa6a9 | E5.70 files/logical.rs default editor reuse and viewport.rs; E5.70 records optimized and desktop checks. Font-dependent directional_reuse_keeps_current_ink_when_only_theme_changes is ignored by default. |
| e54032f557e7 | E5.71 optimized loaded desktop runs with indexing, inference and streams. Historical harness evidence, not ordinary unit-test coverage. |
| de5fcb5a3384 | E5.72 main.rs enables AccessKit on request and forwards native actions. Private activation and loaded measurements recorded separately. |
| 366204fa98a6 | E5.73 files/viewport.rs wrapped-row windowing; long_wrapped_paragraph_draws_only_visible_rows and wrapped_rows_preserve_positions_and_offscreen_accessibility pass. |
| 193ca0756973 | E5.74 optimized release desktop measurement matrix. Correctness passed, both editors missed the 25 ms loaded typing target. |
| a91a94b1bdad | E5.75 native accessibility after Navigator selection; logical/access.rs and main.rs. Historical 12 X11/GNOME checks include corrected font/source offsets. |
| d28fd07a9dab | E5.76 native Orca/Speech Dispatcher private ALSA file sink, four GNOME trials. Nonzero PCM is not hardware listening certification. |
| 8a690edfa198 | E5.77 files/autosave.rs two-second guard, idle saves and conflicts; repaint experiment and desktop measurements recorded in E5.77. Performance gate remains open. |
| 864d45e37085 | Windows archive release on dell, identified build tree and verification in PLAN. This is evidence for that build only, not current Windows release qualification. |
| 62365cba2954 | E5.78 native reader attribution across 42 steps in six GNOME sessions. AT-SPI, Orca, Speech Dispatcher and PCM evidence tracked separately. |
| 9810be9cebbf | E5.79 first caret publication, files.rs accessible_caret_survives_focus_requested_after_layout passes. Six native GNOME sessions in record. |
| 08847540423b | E5.80 opt-in render overlap and repaint traces, main.rs and files/autosave.rs. Combined-load 25 ms target remains unmet. |
| 19b2591e4131 | E5.81 files/syntax.rs bounded syntax pages, files/viewport.rs large windows; large_windows_bound_line_count_width_and_source_bytes passes. sdk/check-editor-large-source.py records desktop gate. |
| 85035a0c7104 | E5.83 nine optimized memory samples, viewport and syntax overhead. Historical RSS measurements in E0 record. |
| 97a599c73bdf | E5.84 viewport.rs block geometry without full drawable cache; offscreen_measurement_does_not_cache_the_whole_document_as_ink passes. |
| a668c5b8b11f | E5.85 viewport.rs moving_syntax_window_releases_old_ink_metrics_but_pending_edits_reuse_them passes. Nine memory samples recorded. |
| f0545d4af537 | E5.86 sdk/check-editor-large-source.py repeated navigation matrix, 144 painted jumps and six disk transitions. Timing is from isolated release run. |
| bdc079ef743e | E5.87 viewport.rs whole_lines and geometry reuse; whole_line_colour_changes_preserve_wrapping_ink_and_cursor_positions passes. |
| 7e6f9846006a | E5.88 direct programmatic large-source jumps in files.rs/viewport.rs; E5.88 repeats desktop navigation matrix and reports timing and memory. |
| 69cb15a1df31 | Open speech reliability. E5.78 improves event attribution but private PCM and retries cannot certify audible output or physical devices. |
| 0abcca6b1fe1 | Open physical mixed-DPI, complete bidi/IME and macOS/Windows accessibility qualification. Verified reversed runs cover a bounded subset only. |
| a2c133782165 | Open packaged equivalent-load profiling and production virtualized editor decision. E5.74 and E5.80 show remaining latency gap. |

## Packaged prose editing under two streams

The writer page now builds an identity map for ordinary Unicode prose without possible projected Markdown syntax. Indented lines, carriage returns and potential structural characters use the full Markdown tree. The page still applies ordinary Markdown editing and review rules. The differential test compares the projection and source positions, including a transition from plain text to bold.

Both Linux builds used the normal features, LTO disabled and 16 codegen units. The extracted executables matched their release outputs. Package SHA-256 begins with `00a538f89e7b` and `3bed84d8af99` respectively. The builds include other intervening work, so this comparison cannot isolate a causal effect on overall presentation.

Run [measure-editor.py](../sdk/measure-editor.py) on each extracted binary. Omit `--formatted` to measure the source editor.

```sh
env -u WAYLAND_DISPLAY python3 sdk/measure-editor.py "$binary" --streams --driver nvidia --mixed-prose --count 24 --hz 60 --formatted
```

The harness checked the selected driver and process device on an RTX 5080 under private Xvfb. Each run used the same 127,200-byte mixed Latin, Hebrew and Arabic document, checked 52 edits and 52 switches including warmups, performed two real saves and verified both completed replies. Each row reports p95 milliseconds for 24 inserts, 24 deletes and 48 cached switches. Widget time is the insert event's editor work. Visible latency includes input delivery and X11 pixel observation.

| Run in order | Widget | Insert | Delete | Switch |
| --- | ---: | ---: | ---: | ---: |
| [Earlier page](workspace-examples/prose-load/old-formatted.json) | 18.25 | 126.58 | 118.57 | 118.11 |
| [Updated page](workspace-examples/prose-load/new-formatted.json) | 4.03 | 110.03 | 109.57 | 109.08 |
| [Updated source](workspace-examples/prose-load/new-source.json) | 2.94 | 109.32 | 108.07 | 107.34 |
| [Earlier source](workspace-examples/prose-load/old-source.json) | 3.46 | 106.55 | 106.98 | 106.10 |

The page widget cost moved close to source editing. All four runs missed both the 25 ms typing and 100 ms switching goals. An independent CPU inference run was active on this shared host. These are stress observations. Dedicated-host, physical presentation, styled source and virtualized editor comparisons remain separate gates.

### Repeat without concurrent inference

A repeat on the same shared Linux workstation used the exact same packaged binaries, document hash, stream configuration, display and command. The other local inference task had ended. No compilation or model work was scheduled during these four samples. The machine was not reserved for this test. The timings below are p95 milliseconds.

| Run in order | Widget | Insert | Delete | Switch |
| --- | ---: | ---: | ---: | ---: |
| [Earlier page](workspace-examples/prose-load/repeat-old-formatted.json) | 14.64 | 49.12 | 49.63 | 64.20 |
| [Updated page](workspace-examples/prose-load/repeat-new-formatted.json) | 2.90 | 46.13 | 48.02 | 62.96 |
| [Updated source](workspace-examples/prose-load/repeat-new-source.json) | 2.15 | 48.81 | 47.82 | 63.82 |
| [Earlier source](workspace-examples/prose-load/repeat-old-source.json) | 2.10 | 49.85 | 46.78 | 56.87 |

All 208 edits, 208 switches, eight saves and eight complete replies were checked. This repeat met the 100 ms switch goal in all four runs. None met the 25 ms visible edit goal. The marked difference from the stress run warrants separate reporting of competing workloads. Widget CPU time alone does not explain visible latency.

## Working indicator and editor latency

A visible assistant used to request a redraw on every pass. The trace also
showed elapsed time, Git status and autosave deadlines in the repaint list.
In bevy_egui 0.43.1 the output system checks for a pending repaint each pass.
A delayed egui request can therefore keep the desktop rendering before its
deadline. QT now checks these deadlines and the balance refresh on ordinary
desktop ticks. The focused native indicator requests the 100 ms fallback while
visible. Input and worker events can wake it earlier. The quiet and unfocused
fallback is 500 ms. Timer-only work can run up to one poll late. Extension
animations schedule a wake at the next frame, coalesced per window. Intervals
longer than a poll are reconsidered on the next tick.

The four runs below used separate extractions of two Linux packages on the
same shared RTX 5080 and private 60 Hz Xvfb displays. Each used the same
127,200-byte mixed-script document and two real loopback streams. Each checked
52 edits and 52 cached switches including warmup, both saves and both finished
replies. Latencies are p95 milliseconds to observed pixels. Prior work counts
inputs with an earlier Bevy schedule already through Last and still awaiting
render-system return, across 48 measured edits.

| In run order | Insert | Delete | Switch | Prior work | Render returns/s while typing |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Control](workspace-examples/working-latency/control3.json) | 45.09 | 47.79 | 62.56 | 48 | 60.15 |
| [Updated](workspace-examples/working-latency/final1.json) | 40.63 | 40.35 | 55.06 | 12 | 36.23 |
| [Updated](workspace-examples/working-latency/final2.json) | 42.78 | 34.36 | 60.95 | 7 | 36.46 |
| [Control](workspace-examples/working-latency/control4.json) | 60.65 | 55.77 | 68.08 | 48 | 55.07 |

[Board samples](workspace-examples/working-latency/board.csv) record the run,
local timestamp, utilization, memory and board power immediately before and
after each trial. Utilization rose from 3% to 21% during the last control and
other workloads continued. The cleaner first control also had earlier work
outstanding on every edit. No visible intermediate edit was sampled. For the
two updated p95 insertions, dispatch and handoff together took 0.60 and
0.59 ms, while render-system calls lasted 35.38 and 37.17 ms. Pixels could
be observed before those calls returned. These times include possible
presentation waits and cannot establish GPU execution time, queue depth or
physical scanout. The 100 ms switch goal passed here. The 25 ms typing goal
remains open.

### Six seconds without input

After three seconds to settle, the same fixture measured six seconds with both
streams active and six more after both completed and the editor settled again.
It checked first-row pixels at interval boundaries and verified the exact
replies. The counts below are render-system returns and process CPU seconds
summed over threads. The [control](workspace-examples/working-latency/control-rest.json)
received 120 and 120 fragments during the first interval. The
[updated package](workspace-examples/working-latency/final-rest.json) received
120 and 119.

| Build | Streaming returns | Streaming CPU s | Idle returns | Idle CPU s |
| --- | ---: | ---: | ---: | ---: |
| Control | 346 | 7.34 | 342 | 7.29 |
| Updated | 240 | 5.16 | 27 | 0.97 |

The number of idle returns fell by 92%. A 500 ms fallback is a maximum wait
between checks, not a cap on other event-driven redraws. The measured editor
still used about 16% of one CPU core at rest under tracing. These short trials
on a busy GPU cannot establish application energy use or an idle power budget.

With tracing disabled, the [updated build](workspace-examples/working-latency/final-plain.json)
measured 41.73/47.16/62.63 ms and the [control](workspace-examples/working-latency/control-plain.json)
53.14/47.33/64.95 ms for insert/delete/switch. The two additional runs verified
104 edits, 104 switches, four saves and four replies. [Periodic board readings](workspace-examples/working-latency/rest-and-plain-gpu.csv)
started during the control rest run and continued through the updated rest,
updated untraced and control untraced runs. Delete p95 was similar in this pair.
The runs do not establish a consistent improvement for every operation.

### Reproducing the working indicator comparison

The package script used cargo-packager with the production desktop feature set.
The control Debian SHA-256 was `6be498a817361e3abf53a5ad891ffd6a0ccea0cd487e375cc43b93bff489f2ab`
and the updated package was `e2fa654cedb89da051f093d8add1a2f6de485629d374f6e3230e017f59420d0f`.
The JSON files identify the extracted executables by hash. Use new output
directories per build. Drop `--trace --pending` for the untraced pair.

```sh
export CARGO_TARGET_DIR="$PWD/target" CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --release --locked -p qt-app -p qt-cli -j3
bash packaging/scripts/package.sh --skip-build --formats deb --dist "$dist"
dpkg-deb -x "$dist"/*.deb "$root"
binary="$root/usr/bin/qt"
cmp target/release/qt "$binary"
cmp target/release/qt-cli "$root/usr/bin/qt-cli"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-editor.py "$binary" \
  --streams --driver nvidia --mixed-prose --count 24 --hz 60 --formatted --trace --pending
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/measure-editor-rest.py "$binary"
```

### Checking behavior while waiting

The same extracted executable passed the following private Linux checks.

- `sdk/check-extension-working.py "$binary" "$out"` observed both custom frames
  and pixel changes inside the native spinner. Static, message-only, hidden,
  restored, second-thread, completion and reload states passed. With
  `--reduced`, the control displayed Bravo after Alpha. The updated build
  kept Alpha during 2.5 seconds of unrelated keyboard repaints and the native
  indicator area stayed still. The harness captures frames before running OCR
  because OCR between captures can accidentally sample only one phase.
- `sdk/check-editor-autosave.py "$binary"` and the same command with
  `--source` verified two pending drafts, an edit in Focus and an external
  conflict. The first edit preserved the heading marker in Page and inserted
  before it in Markdown. Six saves appeared after 2.02–2.11 seconds. The
  earlier harness expected Markdown bytes in Page and spent part of the first
  deadline changing modes on the second file. The updated check makes the
  choice explicit before typing and checks the original file with both edits
  outstanding.
- `sdk/check-run-status.py "$binary" "$out"` showed live shell output and
  retry status, then displayed the exact response after a 503 and one retry.
  [Concurrent extension reload](audit-desktop-host.md#concurrent-reload-during-streaming)
  separately verified callbacks and draft isolation.

These observations cover the primary window. Detached-only typing and a fully
unfocused pair of windows were not timed. The native indicator follows the
slower background fallback when both windows lose focus.

### Cached project activation and numeric prose

The two-stream workload switches between a 127,200-byte mixed Latin, Hebrew and Arabic manuscript and a small Rust file in a second project. A year, time or quantity at the beginning of a line used to make the manuscript rebuild its entire Markdown tree after each edit. Page now checks for a possible ordered item first. A marker with one to nine digits, a period or closing parenthesis, and a separator or end of line still goes through the parser. Indentation, hard breaks and other Markdown syntax retain their existing guards.

The Linux runs below used private 60 Hz Xvfb displays and the Vulkan NVIDIA RTX 5080 driver. Each run used the same article bytes, 52 edits and 52 cached switches including four warmups of each, two verified saves and two exact loopback replies. The table reports p95 milliseconds. Widget measures insertion inside the editor. The other three columns run from X11 input injection through the first matching editor pixels.

| Package and workload | Widget | Insert | Backspace | Switch |
| --- | ---: | ---: | ---: | ---: |
| [Control, Compose](workspace-examples/project-switches/control2.json) | 14.54 | 44.46 | 45.97 | 56.59 |
| [Control, Compose under load](workspace-examples/project-switches/load2.json) | 15.06 | 56.42 | 54.05 | 65.30 |
| [Control, source](workspace-examples/project-switches/source.json) | 2.06 | 34.21 | 33.16 | 53.08 |
| [Numeric prose, Compose](workspace-examples/project-switches/numeric.json) | 2.94 | 35.51 | 33.97 | 55.30 |
| [Numeric prose, Compose under load](workspace-examples/project-switches/numeric-load.json) | 3.18 | 35.24 | 49.38 | 65.52 |

The two loaded runs exercised the external index and inference workers alongside the desktop. Both finished indexing 1,200 files after the measured interval. The control completed 17 CPU generations during typing and 17 while switching. The candidate completed 16 and 17. These are phase-level counts, with no claim that every key overlapped generation.

Under load, the candidate's 65.52 ms switch spent 0.017 ms in synchronous navigation and 32.901 ms in the remainder of the main schedule. Across the 24 measured returns to the manuscript the latter stage had a 26.89 ms median, against 2.05 ms going to the shorter Rust file. This includes other systems and UI work. The measurements cannot attribute all of it to layout. Both projects were already open. Each run met the 100 ms switch target. Typing still missed 25 ms. The improvement in editor processing applies to eligible unmarked prose. Only one paired observation per load condition was made on this shared host.

The optional Linux trace emits only monotonic timestamps for successful keyboard navigation that changes the current project. Each press must have one in-window activation and one corresponding key frame, including warmups. The harness preserves the eight stage durations in microseconds for each switch. A negative residual means X11 returned the expected pixels before the render system returned. The render interval can include waits. Neither it nor the two board readings per run establish GPU execution time, physical scanout or application power.

Reproduce with the extracted Linux deb binary in QT. Build the desktop, CLI and external worker using the release profile with CARGO_INCREMENTAL=0, CARGO_PROFILE_RELEASE_LTO=false and CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16. Place the matching editor_load example beside QT in an examples subdirectory. The example is benchmark infrastructure and is absent from the package.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-switch-timings.py
python3 sdk/measure-editor.py "$QT" --streams --driver nvidia --mixed-prose --count 24 --hz 60 --formatted --trace --switch-trace --pending
python3 sdk/measure-editor.py "$QT" --streams --driver nvidia --mixed-prose --count 24 --hz 60 --formatted --trace --switch-trace --pending --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
```

For the source comparison, omit `--formatted` from the first measurement. The JSON records the binary, worker, model and article hashes where applicable. The control executable starts with `e6cfe0605ee9` and the numeric-prose executable with `7908a86ab4f4`.

The [desktop Enter and history checks](workspace-examples/project-switches/ordered.json) cover a year, a decimal quantity and two ordered-list delimiters. The first run sent the next character 700 ms after Enter. Ordinary prose grouped both actions in one Undo, while the list command made a separate history entry. The final test saved the plain line and waited for that history group to settle before typing. All 26 checks passed on the extracted candidate. Use `sdk/check-page-boundaries.py "$QT" OUT --scenario list_year --scenario list_quantity --scenario list_period --scenario list_number` with a fresh output directory. No undo policy changed.

### Editing a formatted manuscript

The numeric article above exercises the Compose editor with plain paragraphs. The second workload has 650 paragraphs with bold and italic runs, local links, Hebrew and Arabic alongside English, six interlude headings and a coda. Its 116,919 Markdown bytes are identical across the four runs.

On a large marked-up draft, an ordinary edit in a single paragraph or heading separated by blank lines can reuse the surrounding projection. The editor first applies its existing source guards. It then parses the changed line, replaces the corresponding visible text, and adjusts the source positions, formatting spans and escaped punctuation that follow. A list, table, front matter, reference definition, changed line boundary or other uncertain structure takes the full parser path. Saving still writes the author's Markdown directly.

The differential tests compare the visible string, every source position, formatting, atomic ranges, review exclusions and word counts with a full parse. They include repeated changes in nested emphasis, links and headings, Unicode, escaped punctuation, LF and CRLF. The desktop check edits the label of a local link, saves, undoes and redoes, then edits the end of the document and undoes again. It checks raw CRLF bytes and copies the visible prose independently.

Use an extracted optimized Linux executable for QT, with the matching editor_load example in the adjacent examples directory for the second run. The example is a test dependency and ships separately from the package.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-page-boundaries.py "$QT" OUT --scenario long_formatted
python3 sdk/measure-editor.py "$QT" --streams --driver nvidia --manuscript --count 24 --hz 60 --formatted --trace --switch-trace --pending
python3 sdk/measure-editor.py "$QT" --streams --driver nvidia --manuscript --count 24 --hz 60 --formatted --trace --switch-trace --pending --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
```

The [desktop receipt](workspace-examples/formatted-manuscript/desktop.json) records byte counts and SHA-256 after exact comparison for each text check. All seven assertions passed on a 200-paragraph draft, including [the edited link label](workspace-examples/formatted-manuscript/long-formatted-label.png) and absence of novel metadata. The extracted executable matched the build byte for byte. The candidate executable starts with `122e8561c954` and the control with `7908a86ab4f4`.

On source tree `4306244edb523d4d4b5a54ad8ca0a74bb11f35e9`, Linux formatting and strict workspace Clippy passed. The locked research-profile workspace run passed 1,806 tests across 106 summaries, with 45 ignored. Dell verified all 805 input hashes before running the frozen Windows release-profile library tests. The 107 passing Page test names matched Linux exactly. MSVC reported LNK4099 for missing runtime debug information. This check did not exercise native Windows input or change the published release. MacBook was offline during this check.

Each run used a private 60 Hz Xvfb display and Vulkan on an RTX 5080. Editor measures insertion inside the widget. Insert, Backspace and Switch measure X11 input to matching editor pixels in milliseconds. This does not measure physical presentation. Each row includes two active loopback conversations, 52 edits and 52 cached project switches with four warmups apiece, two byte-verified saves and both complete replies. Loaded trials also indexed 1,200 files and completed CPU generations during both typing and switching. The first updated two-stream trial overlapped the separate desktop check. The repeats ran serially on the same shared host.

| Build and workload | Editor p95 | Insert median | Insert p95 | Backspace p95 | Switch p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Original](workspace-examples/formatted-manuscript/base.json) | 18.84 | 37.40 | 44.49 | 43.07 | 52.30 |
| [Updated](workspace-examples/formatted-manuscript/updated.json) | 3.30 | 24.01 | 40.84 | 35.32 | 54.90 |
| [Original under load](workspace-examples/formatted-manuscript/base-load.json) | 20.76 | 41.19 | 51.08 | 59.91 | 62.89 |
| [Updated under load](workspace-examples/formatted-manuscript/updated-load.json) | 3.47 | 32.31 | 68.39 | 42.47 | 64.44 |
| [Original repeat](workspace-examples/formatted-manuscript/baseline.json) | 19.33 | 38.77 | 41.98 | 57.15 | 58.56 |
| [Updated repeat](workspace-examples/formatted-manuscript/candidate.json) | 3.51 | 24.42 | 40.56 | 34.38 | 57.84 |
| [Original repeat under load](workspace-examples/formatted-manuscript/baseline-load.json) | 21.69 | 42.88 | 65.01 | 61.91 | 60.32 |
| [Updated repeat under load](workspace-examples/formatted-manuscript/candidate-load.json) | 3.75 | 26.25 | 43.45 | 42.09 | 60.40 |

The editor p95 fell from 18.84–21.69 ms to 3.30–3.75 ms. Median visible insertion improved in all four pairs. The loaded trials disagree on the high end. The first updated p95 insertion included 33.45 ms between the main schedule and extraction plus 28.07 ms in the render stage. On repeat those stages took 0.07 and 36.46 ms. These intervals include waiting and cannot establish GPU execution time. The original loaded trial completed 17 generations during typing and 18 during switching. The other three loaded trials completed 16 and 17.

All eight runs passed the 100 ms cached-switch target. The updated builds missed the proposed 25 ms visible typing target in every run and exceeded the historical 50 ms comparison on one loaded insertion trial. Across the eight trials 416 timed edits and 416 switches included warmups, and the harness verified 16 save transitions and 16 complete replies. The next performance question is how much earlier render work delays presentation when the editor has already finished.

A separate [ordered-list check](workspace-examples/formatted-manuscript/ordered-break.json) exercised the full parser fallback on the same package. In [Compose and Focus](workspace-examples/formatted-manuscript/ordered-break.png), inserting X between two emphasized Chinese characters retained the list numbering, indentation, backslash hard break, emphasis delimiters and original CRLF bytes. Initial and edited visible copies, Save, Undo, Redo and absence of manuscript metadata passed in both layouts. Repeat with `sdk/check-page-boundaries.py "$QT" OUT --scenario ordered_break --scenario ordered_break_focus`.

### Where a manuscript edit waits

Owner488 splits each edit's CPU timeline at the Bevy 0.20.1 window preparation and render graph submission boundaries. Use the optimized package whose desktop executable SHA-256 starts with `dfb8acc7094c`. The test helper and manuscript are the same as in the previous section. The hooks run only with Linux phase tracing and `QT_EDITOR_RENDER_TRACE` enabled.

The trace records the same monotonic Last timestamp across the main schedule, extraction and the render world. No text or file identity is logged. The SDK checks every key window, including warmups, against one matching key frame, graph record and render return. The per-direction p95 breakdown belongs to the single edit at that rank. The ten signed durations in each row add up to the observed input-to-pixel interval.

- **Windows** brackets `prepare_windows`, which includes acquisition of the window texture. Other scheduled work can run between the probes.
- **Graph** covers render-system entry through the start of the graph's Submit set. **Submit** brackets that set, including pending command buffers and uncovered swap chains.
- **Finish** includes the rest of the graph, submission of screenshot and readback commands, presentation and screenshot collection. The signed residual allows pixels to become observable before the render system returns. These timers cannot isolate a Vulkan call, GPU execution or physical scanout.
- **Earlier work** counts edits injected after a previous main schedule reached Last and before its render return. The raw records also give the count and remaining duration at handoff, including earlier schedules reaching Last after injection.

The first pilot incorrectly included two post-measurement save checks in the timing window. The checker refused that run. The harness now analyzes the captured edits before testing both save transitions. The independent synthetic suite exercises fourteen invalid cases and includes a visible pixel change preceding the render-system return.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-render-timings.py
python3 sdk/check-switch-timings.py
measure_manuscript() {
  python3 sdk/measure-editor.py "$QT" --streams --driver nvidia --manuscript \
    --formatted --count 24 --trace --pending --switch-trace --render-trace "$@"
}
measure_manuscript --hz 60 --present fifo
measure_manuscript --hz 60 --present auto
measure_manuscript --hz 60 --present auto --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
measure_manuscript --hz 60 --present fifo --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
measure_manuscript --hz 120 --present fifo
measure_manuscript --hz 120 --present auto
```

Each trial used a separate private Xvfb display on the shared RTX 5080 host. The table gives p95 milliseconds. The last column is Finish for the same observed p95 insertion. The render world confirmed the requested presentation policy. Driver fallback remains possible.

| Request and display | Insertion | Backspace | Switch | Earlier work | After submission at insertion p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [FIFO at 60 Hz](workspace-examples/render-handoff/fifo.json) | 42.46 | 40.74 | 61.66 | 6/48 | 34.81 |
| [AutoNoVsync at 60 Hz](workspace-examples/render-handoff/auto.json) | 47.56 | 52.96 | 59.76 | 13/48 | 42.92 |
| [AutoNoVsync at 60 Hz under load](workspace-examples/render-handoff/auto-load.json) | 45.36 | 47.08 | 63.33 | 11/48 | 37.47 |
| [FIFO at 60 Hz under load](workspace-examples/render-handoff/fifo-load.json) | 45.97 | 61.93 | 60.78 | 13/48 | 38.39 |
| [FIFO at 120 Hz](workspace-examples/render-handoff/fifo120.json) | 70.16 | 38.79 | 60.15 | 8/48 | 29.11 |
| [AutoNoVsync at 120 Hz](workspace-examples/render-handoff/auto120.json) | 35.24 | 37.25 | 54.59 | 6/48 | 14.72 |

Across the four 60 Hz runs, window preparation stayed below 0.4 ms and graph submission below 0.6 ms on all 192 measured edits. Finish took at least 25 ms on 35 edits, 29 of them with no earlier frame outstanding at injection. The loaded FIFO Backspace at p95 shows a second source of delay. Dispatch took 24.42 ms and handoff took 13.29 ms, including 12.91 ms of earlier render work. Each loaded run finished indexing 1,200 files and completed 15 CPU generations while typing and another 16 or 17 while switching.

The virtual 120 Hz FIFO insertion at p95 spent 32.95 ms reaching extraction after Last. Earlier work still had 32.71 ms to run. The six trials verified 312 edits and 312 switches including warmups, twelve saved transitions and twelve complete replies. All cached switches met the 100 ms target. Neither policy met the 25 ms typing target. Keep FIFO by default. Changing the Xvfb frequency is insufficient evidence for changing physical display policy.

### Native Wayland startup on shared-memory compositors

The first native Wayland run failed before the editor opened. A private nested Sway compositor using Pixman advertised shared memory without DRM or Linux DMA-BUF support. Bevy 0.20.1 saw an empty presentation mode list and panicked with FIFO on the NVIDIA 595.112.07 driver. The process also faulted in the driver's asynchronous compute pipeline compilation path. Both failures reproduced without the timing hooks and with normal driver discovery. The observations do not establish whether one failure caused the other.

On Linux, QT checks the initial Wayland registry before renderer selection. A compositor offering shared memory and neither GPU buffer protocol gets a preference for Mesa llvmpipe. Bevy uses normal selection if it cannot find that adapter. X11, inherited Wayland sockets, explicit adapter or fallback settings, unsuccessful probes, and compositors advertising DRM or DMA-BUF keep their normal selection. The [startup compatibility check](#unsupported-wayland-surfaces) below covers the case where the selected driver cannot present on that compositor.

For the native check the app connects only to Sway. The harness verifies the focused xdg-shell surface belongs to QT. The private X server supplies input and samples the composited pixels. An initial 1320-wide Pixman output produced skewed X11 readback despite a correct native capture. A 1344-wide output with a 24-pixel right gap keeps the QT surface at 1320 × 880 and aligns readback. These tests include the nested compositor's costs and cannot represent physical Wayland latency.

To repeat, put Sway and swaymsg on PATH. Use the previous commands with the NVIDIA driver constraint removed. With a fresh desktop process, no driver list, adapter name or fallback override is provided. The measurement harness requests Vulkan and checks the render world's chosen adapter. The separate startup smoke check omitted even the backend and trace variables.

```sh
unset DISPLAY WAYLAND_DISPLAY
args=(--streams --manuscript --formatted --count 24 --hz 60 --trace --pending --switch-trace --render-trace --present fifo)
dbus-run-session -- python3 sdk/measure-editor.py "$QT" "${args[@]}" --wayland
python3 sdk/measure-editor.py "$QT" "${args[@]}"
```

The [Wayland](workspace-examples/render-handoff/lvp-wayland.json) and [X11](workspace-examples/render-handoff/lvp-x11.json) controls used `--driver lvp` on the original executable. Both selected the same LLVM 22.1.2 software adapter and completed the same two-stream manuscript workload. The software-only X11 run reached 21.77 ms insertion and 25.23 ms Backspace at p95. These results do not establish a benefit from replacing acceleration on supported desktops.

The updated extracted desktop executable starts with SHA-256 `75bdb78d6c49`, from the Debian package beginning `ce5f83d395f1`. With no graphics overrides it opened a focused 1320 × 880 native Wayland window and painted the draft area. The [native Wayland workload](workspace-examples/render-handoff/normal-wayland.json) selected llvmpipe and reached 38.83 ms insertion, 51.33 ms Backspace and 70.11 ms switch at p95. [X11](workspace-examples/render-handoff/normal-x11.json) retained the RTX 5080 and reached 38.19, 42.26 and 59.03 ms. Across both software controls and both updated runs the harness checked 208 edits, 208 cached switches, eight save transitions and eight complete replies. No intermediate edit image was sampled. Physical displays, accelerated Wayland and unsupported forced adapter combinations remain unqualified.

The final Linux snapshot passed formatting, strict locked workspace Clippy and 1,807 tests across 106 workspace summaries with 45 ignored. The dependency lock added the existing Wayland client to qt-app's direct dependencies without changing any package versions.

### Unsupported Wayland surfaces

The original NVIDIA-only startup on a private Sway compositor had an empty list of presentation modes. The first attempted fix issued an application exit event and removed the window handle. It printed a diagnostic, but Bevy could still run that frame and the driver faulted during shader compilation. That attempt failed qualification.

The Linux desktop now borrows the actual Winit primary window and the renderer's chosen instance and adapter during startup. It checks for a supported format and presentation mode before configuring the window. The temporary query surface is dropped without presenting a frame. If the query fails, QT explains the problem and the driver choices on stderr, drops the desktop to run its normal draft and runtime cleanup, and exits with code 1 before drawing. Winit keeps ownership of the display. No graphics setting is persisted. The diagnostic is terminal output, so desktop launchers that hide stderr may not show it.

Use a machine whose NVIDIA driver is incompatible with the isolated shared-memory compositor for the negative checks. Set QT to the extracted executable and ensure Xvfb, Sway and swaymsg are on PATH. The two optional switches are tested independently. Omit them on a host without a known incompatible adapter.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dbus-run-session -- python3 sdk/check-wayland-startup.py \
  "$QT" startup.json --incompatible-icd /usr/share/vulkan/icd.d/nvidia_icd.json \
  --incompatible-adapter NVIDIA
```

The guard covers a selected device that cannot present on the primary Wayland surface. See the [separate adapter check](#missing-linux-graphics-adapter) for systems where discovery itself fails. Later device loss and accelerated physical Wayland displays need separate checks.

Owner489 used extracted desktop SHA-256 `4c0ff1ad7c917d285ac821102197273f62d343157a585ca25a9a62390c633166` from the Debian package beginning `e952cd8c3b75`. Five fresh private compositor runs produced [identical startup receipts](workspace-examples/render-handoff/startup.json). Each normal launch painted a focused window. Isolating the NVIDIA driver with `VK_DRIVER_FILES` and explicitly selecting NVIDIA with `WGPU_ADAPTER_NAME` each gave exit 1 with driver guidance, no panic and no signal. Help and version still worked. Both `serve` and `--headless` returned a healthy response on ephemeral loopback ports with no display and shut down cleanly on SIGINT. The test draft retained its original bytes.

On the same build the [native Wayland trial](workspace-examples/render-handoff/startup-wayland.json) selected Mesa llvmpipe and the [X11 trial](workspace-examples/render-handoff/startup-x11.json) selected the RTX 5080. Together they checked 104 edits, 104 cached switches, four save transitions and four complete replies. Wayland p95 insertion, Backspace and switch were 52.47, 52.48 and 71.59 ms. X11 measured 50.87, 46.10 and 55.94 ms. Both passed cached switching and missed 25 ms typing. Formatting, strict Clippy and the locked Linux research-profile workspace suite passed with 1,807 tests and 45 ignored.

### Missing Linux graphics adapter

With Vulkan selected and a nonexistent driver manifest, the preceding package exited 101 on private X11 after registering the project and writing layout and recovery state. The Linux desktop now checks adapter availability before opening the runtime. This uses a temporary wgpu instance with Bevy's backend and fallback preferences. Bevy retains ownership of device creation. A missing adapter produces driver guidance on stderr and exit 1. The later Wayland check still tests the actual window. Successful discovery cannot guarantee surface creation, device creation, or survival after device loss.

Owner490 used extracted Linux desktop SHA-256 `14cdad8157b0ed9548f2a4438f9432215a106bd61e9fee51b44f8920191143c3` from Debian package `2c2d538dccd9ad6c0156ae37cecdbda28fbc209466ce30084e92d4dcf8fa656c`. The [startup check](workspace-examples/adapter-check/startup.json) above now tries a missing Vulkan manifest on private X11 and native Wayland with separate fresh projects. Each preserved project bytes, left the agent directory absent, and passed help and version. Both server entry points passed loopback health and clean shutdown with no driver or display. Normal Wayland painted, and both incompatible driver selections still reached the surface diagnostic.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/compare-desktop-startup.py "$PREVIOUS_QT" "$QT"` to compare two extracted binaries. [Eight launches](workspace-examples/adapter-check/compare.json) in alternating ABBA order measured process start to the first sampled nonblank 1320 × 880 X11 window. Each used a fresh home and project with warm executable caches. The median rose from 760.19 to 775.74 ms. Ranges overlapped (658–860 and 721–983 ms), and window discovery polls at 100 ms. This sample cannot isolate the cost of repeated adapter discovery or establish physical display latency.

[Additional override checks](workspace-examples/adapter-check/overrides.json) restricted Vulkan to NVIDIA with forced software fallback. The adapter check refused startup. Adding an explicit NVIDIA name reached the Wayland surface diagnostic instead, preserving Bevy's preference. The adjacent CLI printed its version with a missing driver. Formatting, strict workspace Clippy and the locked workspace suite passed with 1,807 tests passed and 45 ignored.

Each extracted desktop run used `python3 sdk/measure-editor.py "$QT" --streams --manuscript --count 24 --hz 60 --formatted --trace --switch-trace --pending --render-trace --present fifo`, adding `--wayland` in the private compositor session. Each verified 52 edits, 52 switches including warmups, two saves and two completed loopback streams. The [Wayland llvmpipe run](workspace-examples/adapter-check/startup-wayland.json) measured insertion, deletion and switch p95 of 178.87, 167.70 and 201.13 ms. The [X11 NVIDIA run](workspace-examples/adapter-check/startup-x11.json) measured 108.97, 174.19 and 178.25 ms. Both missed 25 ms editing and 100 ms switching. The host had 24 logical CPUs and a one-minute load average of 30.34 immediately afterward. Other CPU-intensive work overlapped these trials. These are loaded functional checks only.

### Time inside Vulkan presentation

Owner491 used the [same packaged Linux executable](#missing-linux-graphics-adapter) with the 116,919-byte formatted manuscript, two streaming conversations and private 60 Hz Xvfb on an RTX 5080. The SDK builds [a temporary explicit layer](../sdk/qt-present-layer.c) with cc and the installed Vulkan development headers only for `--vulkan-trace`. The isolated QT child loads it from a private temporary directory. No installation, application rebuild or desktop environment change is needed. The layer supports this benchmark's sequential probe and renderer with one active instance and device. An initial pilot stalled before window creation. Keeping the Vulkan dispatch functions private to the layer resolved it.

Each edit including warmups must have one successful, single-swapchain `vkQueuePresentKHR` call inside its render system after graph submission. The harness measures elapsed time on the calling thread with CLOCK_MONOTONIC. It checks the presentation start against observed pixels and preserves signed time from render return to the observation. It records the mode and minimum image count passed to successful `vkCreateSwapchainKHR`, which can differ from Bevy's request. This does not measure actual queue depth, GPU time or physical scanout.

| Requested | Vulkan mode and minimum images | Insert p95 ms | Backspace p95 ms | Switch p95 ms | Present p95 ms across edits | Calls ≥25 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [FIFO control](workspace-examples/vulkan-present/control.json) | Layer off | 38.90 | 52.85 | 60.13 | — | — |
| [AutoNoVsync](workspace-examples/vulkan-present/mode-auto.json) | Immediate, 3 | 40.40 | 41.09 | 59.82 | 34.28 | 4/48 |
| [FIFO](workspace-examples/vulkan-present/mode-fifo.json) | FIFO, 3 | 94.99 | 120.08 | 54.80 | 35.66 | 11/48 |
| [Mailbox](workspace-examples/vulkan-present/mode-mailbox.json) | Immediate, 3 | 60.36 | 67.73 | 57.03 | 35.93 | 10/48 |
| [One-frame FIFO](workspace-examples/vulkan-present/mode-fifo-one.json) | FIFO, 2 | 39.87 | 35.28 | 55.35 | 15.67 | 1/48 |
| [FIFO with indexing and CPU inference](workspace-examples/vulkan-present/mode-load.json) | FIFO, 3 | 58.47 | 48.20 | 64.79 | 38.64 | 14/48 |

The control disables only the Vulkan layer. All six runs verified 312 edits, 312 switches including warmups, 12 disk transitions and 12 complete replies in total. The loaded run indexed 1,200 files and completed 15 generations during edits and 17 during switches. Of 240 measured instrumented edits, 40 spent at least 25 ms in presentation and 25 of those had no earlier render outstanding at injection. The maximum time from graph submission to call entry was 0.236 ms, and from call return through render return was 1.723 ms. On the loaded insertion at p95, presentation took 38.08 ms, dispatch 15.89 ms and the main schedule 5.29 ms. Pixels appeared 3.25 ms before render return.

Mailbox and AutoNoVsync both reached Vulkan as Immediate. Bevy 0.20.1's window mode selection allows this fallback. The differing results for identical modes and the FIFO control show why these single trials on a shared host cannot rank modes or isolate instrumentation overhead. Retain the desktop default. Repeat one-frame FIFO under combined load on an accelerated physical display before considering a change. All six trials missed 25 ms typing and passed 100 ms cached switching.

To repeat, point QT at the extracted executable and place the optimized editor_load example in examples beside it for the last run.

```sh
unset DISPLAY WAYLAND_DISPLAY
python3 sdk/check-render-timings.py
args=(--streams --driver nvidia --manuscript --formatted --count 24 --hz 60 --trace --pending --switch-trace --render-trace)
python3 sdk/measure-editor.py "$QT" "${args[@]}" --present fifo
for mode in auto fifo mailbox fifo-one; do
  python3 sdk/measure-editor.py "$QT" "${args[@]}" --vulkan-trace --present "$mode"
done
python3 sdk/measure-editor.py "$QT" "${args[@]}" --vulkan-trace --present fifo --model models/SmolLM2-135M-Instruct-Q4_K_M.gguf
```

### Windows without an interactive desktop

Owner498 ran only on dell's noninteractive Session 0 with new project and home directories. The [baseline observations](workspace-examples/windows-station/baseline.txt) distinguish three checks. The extracted 3bd0a8d6 executable matched the distributed ZIP. Both version checks and all three help commands worked. A normal desktop launch exceeded the 30 second limit. In a separate 100 second observation of cd0b24e9, the process owned a 1320 × 880 window that remained hidden at every sample. Forcing DirectX 12 on that older package produced a surface configuration panic. No input was sent to an interactive desktop.

The desktop now reads the current process window station's visibility flag before registering the project or starting Bevy. This avoids guessing based on SSH variables or the session number. A noninteractive station gets an explicit error directing the user to a signed-in desktop, qt-cli or qt serve. Script workers, server mode, argument errors, help and version retain their earlier dispatch. A station capable of showing windows can still have driver or presentation problems.

The Windows runtime checker runs both executables with the system PATH, checks desktop help and both ways of reaching server help, and checks for unexpected state in the private project and home. Only Session 0 runs the negative GUI launch. It requires exit 1, a desktop diagnostic and no panic. Interactive runs report that this negative check was skipped. A visible Write window, hardware presentation, Play and Test from a selected passage still require separate interactive verification.

#### Rehearsing the Windows source archive

The release source manifest now includes `sdk/fixtures/navigation-page.rhai`. The navigation unit test reads it at compile time. A production-only build could previously pass without the file. Owner498 extracted the archive to a separate directory and ran the named full-page navigation test there with Cargo offline. The test passed with 142 unrelated cases filtered out.

The [input record](workspace-examples/windows-station/inputs.txt) identifies both private trees. The later tree changes only the archive and runtime check scripts. All 836 source files and 2,973 pinned llama.cpp files in the archive matched Git blobs. The same 3,809 SHA-256 checks passed against the source directory on dell. The Windows build used a private copy with a seven-file overlay, under the existing build lock. The isolated CMake cache had recorded the absolute path of the previous build. The check preserved that cache separately and rebuilt the native library. The normal release script uses a stable source path.

The [Linux model picker](workspace-examples/windows-station/model-picker.json) on package 4f4eae105d37 retained the catalog through scope changes and reopening. Only explicit refresh added one request per catalog. The provider tree stayed visible and the loopback provider received no chat POST.

#### Windows package checks on dell

[The Windows check log](workspace-examples/windows-station/checks.txt) records the new desktop executable `4d6aa76b7039` and CLI `013e5488ec46`. Both the portable ZIP and the administrative MSI extraction passed the x64 import, system PATH, version, help and noninteractive desktop checks. The negative desktop launch exited 1 with a diagnostic and no project or home changes. Installer component, shortcut and payload comparisons passed. The CPU-only build was unsigned. The MSVC linker reported LNK4099 warnings about missing Microsoft C runtime debug information.

The [portable ZIP](smb://192.168.2.254/guest/QT/candidate-2026-12-31-e0c4923b94ef/qt-0.1.0-x86_64-pc-windows-msvc.zip) and [MSI](smb://192.168.2.254/guest/QT/candidate-2026-12-31-e0c4923b94ef/qt-0.1.0-x86_64-pc-windows-msvc.msi) are in a separate candidate folder. Each has a .sha256 file. The original release remains in place. Both retrieved SHA-256 digests matched dell. The six ZIP entries passed CRC validation. Both executables, notices and the guide matched the four extracted MSI files byte for byte. The packaged Windows CLI passed help, print, RPC, HTML export, server health and an actual run against a loopback provider with three requests. The staging readback, final readback and previous release checks all passed. Local copies are in `target/dist/windows-dell-owner498`. Administrative extraction leaves actual installation, interactive startup and visible Play/Test open.

### Shared Cargo build directories

The Windows release test build on dell initially stopped before running any test. CMake had recorded the wrapper under the earlier owner498 checkout. The new owner501 path in the same Cargo output directory was incompatible. QT now selects a separate native directory for a different checkout, native dependency path, build root or requested generator. Existing caches remain in place. Archive collection follows the selected directory.

The [two Windows cache records](workspace-examples/windows-relocation/win-cache.txt) show both wrapper and llama.cpp sources in independent Ninja build trees under the same Cargo output directory. A separate [local check](workspace-examples/windows-relocation/cmake.txt) configured and built a minimal CMake project ten times. It switched between two source trees, returned to the first, changed generators and returned to Ninja for both regular and CPU fallback builds. Run `python3 docs/workspace-examples/windows-relocation/cache.py` at the repository root on Linux with rustc, CMake, Ninja and Make. The probe compiles the actual directory selector and checks each recorded source path on every pass.

The [Windows release-profile test](workspace-examples/windows-relocation/native.txt) used source tree `7e81b4896185b507adb2b6e0e7d6c2b35cc3155a` and 814 verified inputs. The previous failing tree was `a28d785ece9efffebbc954f1f4b0e1b32fa5d31a`. Only the native build selector and its caller changed between them. The later Linux unit test was added separately. The frozen MSVC test build took 14m 50s, with LNK4099 warnings for missing Microsoft runtime debug symbols. The Focus input and Harlowe host-exit tests passed initially and in three repeats. The executable was a test host and no distribution packages were replaced.
