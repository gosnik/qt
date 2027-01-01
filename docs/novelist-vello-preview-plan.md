# Vello GPU text in the Novelist preview

Compare Vello GPU text with egui in one read-only Novelist preview. Start with the existing Breakwater draft on an isolated Linux desktop at **1× and 2× display scale**. Use the same logical viewport, font files, font size, content, and input sequence at both scales. Keep the egui preview as the initial default.

Rustsite provides a reference for sending positioned glyphs to Vello on a shared device, composing the result as a texture, and keeping a fallback available. QT's loaded editor measurements include dispatch, main-thread work, rendering and presentation. The experiment needs to measure text work directly as well as the time until the author sees it. [Rustsite GPU typography](../../../data/qtbits/rustsite/README.md#canvas-architecture) · [QT editor measurements](workspace-engine-e0.md#e572-on-demand-accessibility-output)

## N11a · Read-only preview and egui baseline

- Open the preview from Novelist's Write layout. Reuse the [Reference view's](../crates/qt-app/src/views/reference.rs) pin, scroll, zoom, source and selection behavior where practical. Surface the current document and distinguish saved from unsaved text. Use a revision-bound snapshot from the open document and recheck the active project and Novelist registration before presenting new results.
- Open a scratch copy of the [existing Breakwater draft](../crates/qt-novel/tests/fixtures/outline-breakwater.md) in an ordinary Markdown project. Record the source hash. Check scrolling, zoom, selection and copy, switching documents, and following an unsaved edit in the separate editor. The preview has no write action. Verify that revocation or a project switch clears stale preview content and that the benchmark leaves the original and scratch source bytes intact.
- Capture the same preview using egui at 1× and 2×. Hold the font stack and logical viewport dimensions fixed. Choose a viewport that can scroll through the short draft. Record line breaks, selected text, scroll positions and screenshots as a correctness baseline. Record the observed pixels per point, physical target dimensions and actual backend.

## N11b · Optional Vello backend

- Check the Vello version against QT's locked Bevy/wgpu stack. Rustsite's starting reference uses Vello 0.12.1 and wgpu 30.0.2. Verify native compilation and render-target compatibility before integrating. Declare any new dependency in the workspace manifest and dependency guide.
- Keep font selection, wrapping, source ranges, hit testing, selection, clipboard and accessibility in the host. Use identical font bytes and compare glyph positions, line breaks and logical bounds. Keep common layout for the renderer-only comparison. If the production egui path cannot expose equivalent positioned glyphs, keep it as the end-to-end baseline and report any shaping or composition differences separately.
- Draw to a bounded texture with Bevy's existing GPU device and queue. Reuse [offscreen target ownership and presentation](../crates/qt-app/src/viewport.rs) where practical. Keep the normal draw path on the GPU. Make any benchmark capture readback a separate measured operation. Resize or refresh by viewport, scale, font and revision, discard superseded results, and release the target on close or hide. Surface an egui fallback when Vello is unavailable or fails.
- Verify text at both scales before comparing speed. Check accents, emoji fallback, clipping, selection and copy, equivalent line breaks and source ranges, and absence of blank, stale or missing text. Allow antialiasing differences. Check repeated resize and hide/show, switching backends, and fallback with the same draft and selection.

## N11c · Benchmark and make a decision

Run one optimized build containing both backends. Use the [isolated display harness](../sdk/qt_xvfb.py) and reuse the [input-to-visible-pixels approach](../sdk/measure-editor.py). At each scale, pair egui and Vello runs in alternating order. Start from fresh processes for cold measurements and repeat the same interactions after caches warm. Use enough repetitions to report a meaningful p95. Preserve the raw samples.

| Measurement | Run |
| --- | --- |
| Cold preview | Record open-to-first-correct-text latency and separate pipeline initialization and first-use font work where measurable. |
| Warm interaction | Replay the same scroll, zoom and resize inputs. Record input-to-visible median and p95, dropped or stale frames, and the same final viewport and selection. |
| Render cost | Measure main-thread layout and paint preparation, GPU execution when timestamp support is available, upload or copy work, and end-to-end presentation separately. Record cache hits and misses, peak target/cache bytes and idle work. |

Record the commit, selected build profile, hardware and driver, observed GPU backend, refresh and scale, font hashes, fixture hash, viewport dimensions, sample counts and test commands. Add matching screenshots and machine-readable results. Report skipped timing counters explicitly. Use Breakwater for the required end-to-end gate. Treat a long, existing benchmark workload as a separate load test before generalizing to larger manuscripts. [Existing long-draft workload](novelist-manuscript-outline.md#n10b-parser-comparison)

Keep egui as the default until the measured benefit repeats above run-to-run variation and text, interaction, fallback and resource checks pass. The result may justify an opt-in preview backend or further work on layout, caching or frame delivery. Record the observed trade-offs before considering adoption.

## N11d · Qualify a wider rollout if the preview passes

Repeat on long and mixed-script prose, cold font caches, multiple visible panes and representative integrated and discrete graphics. Check keyboard and assistive access, text scaling, device loss or disabled GPU, and packaged startup. Measure retained memory, warm scrolling and first-use latency. Any proposal to use Vello for the editable manuscript has its own gate for caret geometry, IME, selection, undo, accessibility and editor end-to-end latency.

## N11a observations

On isolated Linux X11 at 60 Hz, the Vulkan adapter was an NVIDIA GeForce RTX 5080 with driver 595.112.07. The debug probe binary was eb86bfabaa130cffe030b746587c4fc314ae76c306087a55f45ee45297c43f09. Build with `cargo build --locked -p qt-app --features editor-load-probe` and run `env -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py target/p5-rc/owner41-preview-qt target/p5-rc/owner22-cli target/p5-rc/owner41-preview-r7`.

| Observed scale | Physical preview | Open | Layout and scroll record |
| --- | --- | --- | --- |
| 1× | 274 × 672 | [Capture](workspace-examples/draft-preview/egui-1x.png) | [JSON](workspace-examples/draft-preview/egui-1x.json) |
| 2× | 546 × 1344 | [Capture](workspace-examples/draft-preview/egui-2x.png) | [JSON](workspace-examples/draft-preview/egui-2x.json) |

Both opened with 27 rows at 14 points, zoomed to 25.2 and scrolled 400 logical points. Dock rounding differed by one logical point in width. All eight paired observations had identical per-row character counts, font sizes, dirty flags and row counts. The original comparison rejected the width difference. The revised comparison passed against the recorded samples with a one-point tolerance and exact line checks.

The harness disabled Autosave explicitly in View for this temporary project. It copied the full draft, attempted typing in the read-only pane and verified the clipboard remained unchanged. An edit in the separate manuscript appeared in the preview and survived switching documents and projects. Revocation removed the text. Both original and scratch bytes were unchanged and there was no novel.json. This baseline measures correctness only. The release timing comparison is separate.

## N11b prototype

The optional `vello-preview` build adds a renderer button next to zoom in Draft preview. Start with `QT_PREVIEW_BACKEND=vello` to select it for an experiment. The default is egui. Only the visible preview can request a target. This does not change the editable page or any other Reference pane.

Bevy 0.20.1 and Vello 0.12.1 share wgpu 30.0.2, the device and the queue. The egui TextEdit still lays out and selects text. On a cache miss the renderer uses the same egui rows, glyph origins, nominal sizes and font bytes. It maps characters through the configured typefaces in order. The experiment does not perform a second shaping pass. Rasterization, font fallback and hinting can differ. At small sizes the Vello letters look softer on the tested display.

The image has at most 8,388,608 pixels, with either side limited to 4,096. The render world writes to an RGBA8 storage view and egui samples the sRGB view. Vello returns straight alpha. Rendering an opaque panel and the selection behind the glyphs fixed light streaks visible in the first transparent prototype. A new job owns a fresh readiness signal. While waiting for it, the preview continues to show the current egui text. The GPU image is released when the pane closes, switches to egui or changes dimensions. No normal preview path reads the pixels back to the CPU.

The isolated 1× switch check resumed the selection, copied the same draft, observed target release and obtained a fresh Vello submission on return. The separate mixed check copied Café Zoë and an emoji exactly and exercised an unsupported scalar. A missing glyph in the installed stack returned the entire view to egui. This verifies fallback and clipboard preservation, not native Vello emoji support. The renderer also declines styled and variable-coordinate runs. When content cannot be painted, the toolbar shows egui and explains why on hover. Retry Vello is reserved for renderer failures. Device loss and live transfer between different physical monitors remain untested.

[1× Vello preview](workspace-examples/draft-preview/vello-1x.png) · [2× Vello preview](workspace-examples/draft-preview/vello-2x.png). [1× interaction trace](workspace-examples/draft-preview/vello-1x.json) and [2× trace](workspace-examples/draft-preview/vello-2x.json) come from the debug probe 87eb9048ad82. The 2× image is the subsequent measured release capture. The initial debug screenshot was taken during the egui fallback and was excluded as Vello evidence.

```sh
env -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" target/preview --backend vello --baseline target/egui
env -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" target/switch --backend vello --scale 1 --switch
env -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" target/mixed --backend vello --scale 1 --mixed
```

## N11c paired measurements and decision

**Keep egui for the preview and editor.** The experimental path preserved the same line breaks and produced correct text on Breakwater. Its lowest median time to finished text was still slower than egui for every measured action at each scale. The extra texture and asynchronous handoff bring no demonstrated advantage here. Do not expand to the production editor or require Vello in normal builds. Wider performance qualification is conditional on a revised approach showing a benefit.

[Raw samples and summary](workspace-examples/draft-preview/paired.json) contain 16 fresh processes, four paired openings per scale and 24 samples of each warm interaction per backend per scale. Order alternated within a scale. The table gives elapsed milliseconds from input to the first observation matching the settled text crop. Warm columns show median / nearest-rank p95. The small cold sample is reported as median only.

| Display | Renderer | Cold open | Zoom | Scroll | Resize |
| --- | --- | ---: | ---: | ---: | ---: |
| 1× | egui | 145 | 54 / 126 | 265 / 340 | 57 / 117 |
| 1× | Vello | 408 | 92 / 192 | 302 / 448 | 98 / 201 |
| 2× | egui | 322 | 144 / 166 | 430 / 463 | 162 / 284 |
| 2× | Vello | 572 | 260 / 439 | 543 / 850 | 286 / 509 |

At 1× / 2×, the median of the largest measured TextEdit layout and interaction cost per zoom was 174 / 174 µs for egui and 190 / 192 µs for the Vello path. The latter still uses that same egui layout. Median Vello scene preparation on cache miss took 104 / 102 µs. Initializing its pipeline took 206 / 182 ms. Recording and submitting rendering commands, including any upload work, took 548 / 564 µs median. Asynchronous wgpu-profiler scopes measured Vello GPU time of 147 / 145 µs median and 152 / 149 µs p95. These scopes are not aligned to individual inputs. There is no equivalent isolated egui GPU timestamp. Pipeline initialization, CPU work and presentation overlap. Adding the medians cannot reconstruct the elapsed time.

The largest single texture was 736,512 / 2,935,296 bytes plus a 361,676-byte font blob. Reuse accounted for 925 of 1,221 and 987 of 1,152 sampled render requests. A cache hit skips another scene submission. These numbers exclude allocator overhead, Vello internal buffers and egui's shared atlas. A rolling GPU memory high-water mark and platform compositor drop counters were unavailable. The raw samples show no timeouts or inconsistent final crops in the retained runs. They do not measure every intermediate animation frame or physical display latency.

### Reproduction and evidence limits

The release binary was built from the working tree based on `5d69156`, with SHA-256 `2cd2aba1c77b3596b64916e107ac3c7cbd46b576c35e09d75dc8a3fd38f00831`. The companion CLI was `4332161da3b7efe601586c50f1fc9f04398b0491c18c0a13990ebbbed5528a5b`. The fixture and package pins are in the raw data. The font was epaint_default_fonts 0.36.2 Ubuntu-Light.ttf, SHA-256 `80307b8da7649aa4ee4d484b232140e3ce1ec0ca093073d3c53c8f5a5ced7a70`. Both backends used the same Linux Vulkan RTX 5080 adapter, driver 595.112.07, 60 Hz private Xvfb display and 1320 × 880 logical window. Zoom alternated 160% and 170%, wheel direction alternated and window width alternated 1300 and 1320. The CLI and target paths below assume the default Cargo target directory.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --locked --release -j5 -p qt-app -p qt-cli --features qt-app/editor-load-probe,qt-app/vello-timings
env -u WAYLAND_DISPLAY python3 sdk/measure-draft-preview.py target/release/qt target/release/qt-cli target/preview-pairs --repeats 4 --rounds 6
python3 sdk/report-draft-preview.py target/preview-pairs target/preview-pairs.json
```

The harness checks the unopened state before timing. Each cold 200 × 160 logical pixel crop matched the reviewed screenshot for its renderer and scale. The report cross-checks all repeated warm crop hashes per geometry, the final screenshot, line sequences, font size and scroll offsets within 0.1 point. This is an X11 presentation proxy. The 12 ms button hold sets a sampling floor. Scroll timing includes easing. The probe uses a 150 ms stability window at 1× and 600 ms at 2×, applied retrospectively to locate the first matching frame. An earlier 2× run was discarded because a queued fallback could remain visible beyond 150 ms. The retained 2× run also waits for complete log lines. Other workspace checks ran concurrently on this machine, so use these results as a decision about this prototype rather than a hardware throughput claim.

## Failure recovery and live scale

Build the optional probe with `cargo build --locked -p qt-app --features editor-load-probe,vello-timings`. The desktop still uses egui for layout, text selection, copy and every frame awaiting a matching GPU result. A previously ready target disappearing, a failed submission or a five-second pending timeout releases the registration and image, clears the job and font cache and leaves egui active. **Retry Vello** starts a fresh attempt. A missing target before the first upload is allowed to arrive asynchronously.

On isolated Linux Xvfb with the RTX 5080, desktop `d1b98cd14c5d` first presented the draft and then simulated either [a missing render target](workspace-examples/draft-preview/missing.json) or [a failed submission](workspace-examples/draft-preview/submit.json). Both released one target and [fell back to egui](workspace-examples/draft-preview/lost-target.png) without another presentation until the author clicked Retry Vello. Both [recovered](workspace-examples/draft-preview/recovered.png), copied all 606 original bytes before and after retry and ignored an attempted edit. No manuscript was created. These probes inject an error signal only in the timing build. They do not reset a real GPU. An early fault probe requested a repaint inside the graphics write lock and timed out. The request now runs after that lock is released.

```sh
for fault in missing submit; do
  env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" "target/preview-$fault" --backend vello --scale 1 --fault "$fault"
done
```

### Simulated Wayland scale transition

The [same probe build](workspace-examples/draft-preview/wayland-observations.json) on Vulkan llvmpipe changed one private Sway output from [1×](workspace-examples/draft-preview/wayland-selected-before.png) to [2×](workspace-examples/draft-preview/wayland-scale-2.png) and [back](workspace-examples/draft-preview/wayland-selected-after.png). The narrow dock gave way to a full-width preview at 2×. Vello presented 272 × 432, 1,242 × 480 and 272 × 432 pixel targets, releasing four textures including transient sizes. The active selection copied exactly at all three stages with the isolated clipboard cleared between transfers. The returned selection region was identical and the original file stayed unchanged. This exercises real scale events on one simulated output. A physical monitor handoff, native emoji font and actual hardware loss remain unverified.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-preview-scale.py "$QT" "$CLI" target/preview-scale` on Linux with Sway, Xvfb, Grim, Pillow, Wayland client development files, wayland-scanner and the wlr-data-control protocol XML. The temporary clipboard client talks only to the private compositor.

### Content fallback

Build `5894bb1c771f` also disabled Vello when a font lacked a glyph. That prevented automatic return to compatible drafts. Build `d1b98cd14c5d` distinguishes unavailable content from renderer faults. It remembers an unsupported layout until the request changes and avoids retrying on every repaint. The [mixed-script check](workspace-examples/draft-preview/mixed-recovery.json) copied the emoji and unsupported scalar from the read-only view, then returned to Vello on the unsaved draft. The [backend switch check](workspace-examples/draft-preview/switch-recovery.json) released and resumed the texture with exact copy. Both verified project switching, Back and revocation. The two simulated renderer faults and live Wayland scale check above were repeated on this same build.

### Monochrome emoji

Build `5da962ebedb2` compared the wave and rocket in the same Breakwater-derived draft at 1× and 2×. Both Vello traces resolved the bundled NotoEmoji-Regular outline face, with no fallback. [egui at 2×](workspace-examples/draft-preview/egui-emoji.png) and [Vello at 2×](workspace-examples/draft-preview/vello-emoji.png) show the same glyphs. Both had visible ink at [1×](workspace-examples/draft-preview/emoji-1x.json) and [2×](workspace-examples/draft-preview/emoji-2x.json). The pixel comparison allows small antialiasing and baseline differences. All four previews copied the 631 source bytes and left the file unchanged. This does not cover system color bitmap fonts or joined emoji sequences. The missing-glyph case remains a separate test.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" target/emoji --emoji` with the combined timing and editor probe.

### Native color emoji in Draft preview

The opt-in Linux Vello renderer reads the installed `/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf` on first use. It groups the original layout job’s text into graphemes. This matters for 👩‍🚀 because in the first isolated run, reconstructing text from shaped row glyphs produced two faces. Each supported cluster must shape to a single nonzero glyph in HarfRust with a decodable PNG strike. One centered bitmap occupies the corresponding egui cursor cells. egui still owns wrapping, selection and copy.

The font read is limited to 24 MiB. Each preview font cache allows up to 32 images and 8 MiB of decoded pixels, counted alongside the font bytes. A missing face or exhausted cache leaves individual symbols on the existing outline path. Unsupported multi-character sequences in the candidate ranges return the preview to egui. Candidates cover regional indicators and U+1F300–U+1FAFF starters. This does not establish complete Unicode emoji coverage, color support on other platforms or a performance benefit.

Run the combined optimized probe with `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-draft-preview.py "$QT" "$CLI" target/color-emoji --color-emoji`. The separate `--emoji` control forces the bundled monochrome path.

Build `e29ec2f50e79` used `CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --release --locked -p qt-app --features editor-load-probe,vello-timings -j3` with Noto Color Emoji `9fd0a3d0ce84`. On isolated Linux X11 at [1×](workspace-examples/draft-preview/color-1x.json) and [2×](workspace-examples/draft-preview/color-2x.json), Vello painted three bitmaps including one joined astronaut. Compare the [egui reference](workspace-examples/draft-preview/egui-color-2x.png) with the [Vello result](workspace-examples/draft-preview/vello-color-2x.png). The reference renders a separate woman and rocket in the same space. [All four observations](workspace-examples/draft-preview/color-observations.json) retained the 643-byte selection and original disk contents. The bundled wave and rocket control also passed at both scales. These runs used Select All, leaving individual cursor stops within the sequence unverified.
