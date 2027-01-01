# Dependencies

All crates are declared once in the root `Cargo.toml` under `[workspace.dependencies]`
and pinned by `Cargo.lock`. Add a crate only together with an entry here.

## UI (`qt-app`)

The desktop also consumes the existing `qt-memory` settings and review types and uses `tokio-util` cancellation tokens for OAuth sign-in.

| Crate | Why |
| --- | --- |
| `chrono` | Show recorded run and review times in UTC on the execution timeline. |
| `bevy` 0.20 | Desktop lifecycle, windows, input and GPU rendering. The sprite renderer draws graphs. The PBR feature supplies depth-tested Mesh3d and StandardMaterial for isolated asset previews. Audio, scene loading and default features stay disabled. |
| `bevy_egui` 0.43 | Integrates egui input, clipboard, rendering and AccessKit accessibility with Bevy schedules, including the Unix AT-SPI adapter. |
| `egui` 0.36 | Immediate-mode widgets for project navigation, editors, conversations and dialogs. |
| `skrifa` 0.44 | Validate optional system fallback fonts with the same OpenType parser as egui before registering them. |
| `harfrust` 0.12 | Shape joined emoji as a single bitmap glyph in the optional Vello draft preview. |
| `unicode-segmentation` 1.13 | Keep emoji grapheme clusters intact when mapping preview glyphs to egui cells. |
| `vello` 0.12.1 | Optional `vello-preview` experiment for rendering read-only draft glyphs with the existing Bevy GPU device. |
| `winit` 0.30 | Sets the Linux window icon through the Bevy window handle. |
| `egui_dock` 0.21 | Movable panel tabs, splits, floating surfaces and serialized workspace layouts. |

## Core runtime (`qt-core`)

| Crate | Why |
| --- | --- |
| `tokio`, `tokio-util` | Async runtime, processes, timers; `CancellationToken` for aborts and `AbortOnDropHandle` for MCP stream ownership |
| `reqwest` (rustls) | HTTPS streaming to model providers, multipart uploads for image edits and host-owned resumable Publisher requests in qt-extensions |
| `russh` (ring), `russh-sftp` | Persistent, authenticated SSH transport with separate command and filesystem channels for remote projects |
| `wgpu` 30 (Linux) | Check whether Bevy’s enabled graphics backends can supply a desktop adapter before opening a project. Uses Bevy’s existing features. |
| `wayland-client` 0.31 (Linux) | Read compositor buffer capabilities before choosing a desktop renderer on shared-memory Wayland sessions. |
| `arboard` (Linux) | Publishes copied assistant images to the system clipboard over Wayland or X11 |
| `futures`, `async-channel` | Stream handling; executor-agnostic event channel to the UI |
| `serde`, `serde_json` | Session, settings and wire formats (`preserve_order` keeps settings key order) |
| `anyhow`, `thiserror` | Error handling |
| `chrono` | Timestamps and prompt date |
| `dirs` | Home directory lookup |
| `ignore`, `globset`, `regex` | `.gitignore`-aware `grep`/`find`, glob and regex matching |
| `similar` | Unified diffs for `edit` results |
| `base64` | Image attachments, JWT payloads, PKCE |
| `gltf` (utils, names) | Reads embedded GLB geometry and material accessors for workflow previews without importing external resources |
| `image` (png, jpeg, gif, webp, bmp) | Image dimension sniffing, EXIF orientation, resizing, re-encoding to provider limits and local Instagram carousel JPEG preparation |
| `sha2` | SHA-256 for OAuth PKCE code challenges, deterministic reader-edition revision IDs and binding Dream verification to reviewed research excerpts |
| `unicode-normalization` | NFKC folding for the `edit` fuzzy-match fallback (Pi's `normalizeForFuzzyMatch`) |
| `url` | URL parsing, redirect resolution and host classification for the web tools, conversion of clipboard file URLs to local paths and encoding isolated LibreOffice profile paths for PDF export |
| `rand` | Session entry ids and random UUIDv4 story identifiers for new Twine sources |
| `libc` (unix) | Killing a bash process group on timeout or abort; local timezone abbreviation for the prompt's environment block, macOS worker virtual size before applying RLIMIT_AS |
| `notify` | Cross-platform file watching for live theme reload and visible story relationships |
| `tracing`, `tracing-subscriber` (fmt) | Logging facade for `--log-file` / `--log-stderr` / `--log-level` and `QT_LOG_*` (replaces the archived spdlog sinks); off unless configured |
| `markdown` | Selectable desktop assistant replies, source-positioned Markdown headings for Novelist Outline and CommonMark + GFM to HTML for `/export` and `/share` (replaces the archived md4c renderer; raw HTML is escaped, unsafe link protocols dropped) |
| `tempfile` | Test fixtures, transactional staging for launcher files, bundles, and gateway job results |
| `embed-resource` 3 (build only) | Embeds the qt icon in the Windows executable for the shell and Bevy |
| `windows` 0.62 (Windows only) | Resolves the Start menu Programs folder, creates native shell links, publishes packages with write-through moves and constrains isolated workers and temporary story browsers with Windows jobs, passes private browser pipe handles, creates protected review and browser directories and anchors manuscript reads and edition publication to directory handles. Test builds also create a private clipboard window station and desktop, and can query Restart Manager for aggregate lock attribution on disposable profile files |

## In-process llama.cpp (`qt-llama-sys`, `qt-llama`)

| Crate | Why |
| --- | --- |
| `bindgen` 0.72 (build only) | Generates `qt-llama-sys` FFI bindings for `llama.h`, `ggml-backend.h` and the C shim over `llama-ext.h`, so struct layouts always match the pinned fork |

`qt-llama` otherwise reuses workspace crates (`serde_json`, `regex`, `thiserror`, `tokio`,
`tokio-util`, `dirs`). The C++ library is the PrismML llama.cpp fork, a git submodule at
`third_party/llama.cpp` pinned to `9fcaed763ccda38ea81068ad9d7f991aaddca451` (it adds the
group-128 `Q2_0` ternary format with CPU, Metal, CUDA and Vulkan kernels).
`crates/qt-llama-sys/build.rs` builds it with CMake as static libraries, replacing the
archived `scripts/build_llama_cpp.py`:

- Source: `QT_LLAMA_CPP_DIR` (default `third_party/llama.cpp`). Without the source the crates
  still build, without llama.cpp, and model calls report why (`QT_LLAMA_REQUIRE=1` makes a
  missing source fatal instead).
- GPU backends: `QT_LLAMA_GPU_BACKENDS=auto` (default) enables CUDA, HIP, Vulkan or Metal when
  the SDK and a device are present; `cpu`/`off`/`none` force CPU only; `all` or a list such as
  `cuda,vulkan` request backends explicitly. An auto-detected GPU build that fails is retried
  CPU-only. `cargo build -vv -p qt-llama-sys` prints the selection, and runtime status reports
  `compiledBackends`. `QT_LLAMA_BUILD_PROFILE=full` is the release profile (CUDA+Vulkan+HIP, CUDA
  architectures `75;80;86;89;90`, NCCL/RCCL off).
- `QT_LLAMA_CMAKE_ARGS` passes extra CMake arguments, `QT_LLAMA_CMAKE_GENERATOR` picks the
  generator (Ninja when installed) and `QT_LLAMA_BUILD_JOBS` the parallelism.
- Build tools: `cmake`, a C/C++17 compiler and libclang (for bindgen). Vulkan needs the
  loader and headers, `glslc` and SPIR-V headers (`libvulkan-dev glslc spirv-headers` on
  Debian/Ubuntu); CUDA/HIP need their toolkits. `QT_LLAMA_LOG=1` keeps llama.cpp's log output.

## Project index (`qt-index`)

| Crate | Why |
| --- | --- |
| `rusqlite` (bundled) | Index snapshot store with the FTS5 `index_fts` table; bundled SQLite so FTS5 is always compiled in |
| `tree-sitter`, `tree-sitter-cpp` | In-process C++ parsing for the per-file tree-sitter metadata (replaces the vendored C runtime and grammar) |
| `tree-sitter-md` | Pinned Markdown block grammar for comparing incremental Novelist outline updates with the existing CommonMark parser |
| `tree-sitter-rust`, `tree-sitter-typescript` | Rust, TypeScript and TSX/JavaScript grammars for the Rust and TypeScript code index and tree-sitter metadata |

`qt-index` also uses `qt-core`, `futures`, `regex`, `serde_json`, `tokio` and `tempfile` (dev)
from the lists above.

## Governed memory (`qt-memory`)

| Crate | Why |
| --- | --- |
| `rusqlite` (bundled) | SQLite store at `<agent_home>/memory/memory.sqlite3`; the bundled build provides FTS5 and JSON1, matching the archived schema and migrations without a system SQLite |

## Extensions (`qt-extensions`)

| Crate | Why |
| --- | --- |
| `toml` 1 | Parse versioned workspace package manifests separately from legacy extensions. |
| `semver` 1 with serde | Check SDK compatibility and resolve package dependency ranges. |
| `wasmtime` 38 | Execute explicitly selected component providers with fuel and store limits. WASI is absent. |
| `wit-bindgen` 0.57 | Generate Rust guest bindings for the independently built kinematics example. |
| `wit-component` 0.247 | Encode Rust guest modules into components in the SDK packaging command. |
| `rustix` 1 with fs, process, time and event | Publish immutable workspace packages using exclusive filesystem renames on Unix, anchor novel source reads and edition creation to no-follow directory handles, and set Linux and macOS worker resource limits using the process CPU clock. Poll the private player socket for capture replies while servicing held input. Terminate the private Linux and macOS story player process group if graceful shutdown times out. |
| `libloading` 0.8 | Load explicitly trusted native workspace providers through the versioned C ABI. |
| `ed25519-dalek` 3 | Verify detached workspace package signatures against trusted publisher keys. |
| `rhai` 1 (`sync`, `serde`) | Embedded, sandboxable script language for extensions (decision 2026-11-18, replaces AngelScript): pure Rust, per-run operation limits, no file or network access, disabled `import`/`eval`; `sync` makes engines shareable across the engine's threads |

`qt-extensions` also uses `qt-core`, `async-channel`, `dirs`, `futures`, `serde`,
`serde_json`, `tokio`, `tokio-util`, `anyhow`, `sha2`, stored `zip` archives and `tempfile` for staging from the lists above.

`qt-memory` also uses `qt-core` (messages, hooks and the `Tool` trait), `futures`, `tokio`
(blocking tool execution) and `tempfile` (the dense-indexing spool) from the lists above.

## Subagents (`qt-subagents`)

No crates beyond the lists above: `qt-core`, `tokio`, `tokio-util`, `futures`,
`async-channel`, `serde_json`, `chrono`, `rand`, `libc` (unix, process-group kill) and
`tempfile` (dev). The worker index lock uses `std::fs::File::try_lock`.

## Composition root and CLI (`qt-runtime`, `qt-cli`)

No external crates beyond the lists above. `qt-runtime` combines the workspace crates
(`qt-core`, `qt-llama`, `qt-index`, `qt-mcp`, `qt-memory`, `qt-extensions`, `qt-subagents`,
now also listed in `[workspace.dependencies]` as path dependencies) with `anyhow`,
`async-channel`, `futures`, `serde_json`, `tokio`, `tokio-util`, `tracing` and `tempfile`
(dev). `qt-cli` adds `qt-runtime` and uses `rusqlite` (dev, to inspect the memory store in
its end-to-end tests). `qt-llama` now also uses `anyhow` and `futures` for its
`ProviderBackend` implementation.

## Headless server (`qt-server`)

| Crate | Why |
| --- | --- |
| `hyper` 1 (server, http1), `hyper-util` (tokio), `http-body-util` | HTTP/1.1 server for `qt-cli serve` with unbuffered streaming bodies (SSE and proxied model output). All three were already in the lock file through `reqwest`; the `server` feature adds only `httpdate` |

`qt-server` also uses `anyhow`, `async-channel`, `chrono`, `futures`, `regex`, `reqwest`,
`serde`, `serde_json`, `tokio`, `tokio-util`, `tracing` and `tempfile` (dev). The workspace
`tokio` dependency gains the `net` (listener) and `signal` (Ctrl-C / SIGTERM shutdown)
features.

## System packages

- **Linux:** `pkg-config`, a C toolchain, and development files for xkbcommon (including
  `libxkbcommon-x11-dev`), Wayland, xcb, Vulkan, fontconfig, freetype and OpenSSL. See the
  README for the apt command. At runtime Bevy needs a Vulkan driver; software rendering
  (Mesa lavapipe) works, for example under Xvfb.
- **macOS:** Xcode command-line tools (Metal is used for rendering).
- **Windows:** MSVC build tools (DirectX is used for rendering).

The archived C++ implementation's dependencies are documented in
`archived/docs/dependencies.md`.

## Novel authoring

- `qt-novel` owns portable manuscripts, story reports, revisions and publishing independently of Bevy.
- `qt-novel` uses `html5ever` 0.27 for inert Twine HTML tokenization, `regex` for passage and link syntax, and workspace `sha2` for revision IDs.
- `zip` 0.6 with compression disabled writes portable DOCX, EPUB, and workflow observation containers. The workflow core also uses its archive directory to check the member names of supplied NPZ geometry.

## Offline story formats

[Harlowe 3.3.9](../crates/qt-novel/vendor/harlowe-3.3.9/README.md) supplies the upstream HTML template from Twine 2.12.1. Novelist uses the same pinned template for publication and [Play and Test](novelist-harlowe-plan.md#harlowe-339-compatibility-matrix). In-app playback uses an installed sandboxed Chrome or Chromium. Editing and publication work without launching a browser.

[SugarCube 2.37.3](../crates/qt-novel/vendor/sugarcube-2.37.3/LICENSE) supplies the standalone HTML player for Novelist exports. The stock `story-formats/sugarcube-2.37.3/format.js` from Twine 2.12.1 is stored unchanged with its BSD license. SHA-256 is `64ccdac806a162d250273aba3c39aee85765fedab4cf70e6176154a8c34b8820`. QT extracts the template as data without executing JavaScript. Verify the runtime trace and template insertion contexts before changing versions.

The optional SugarCube player uses [Chrome or Chromium on Linux](novelist-sugarcube-roundtrip.md#play-in-sugarcube-on-linux) or [system-wide Chrome on Windows](novelist-sugarcube-roundtrip.md#windows-private-player) with a private pipe. Native preview and HTML export require no browser installation.
