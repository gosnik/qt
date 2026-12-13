# qt (Rust + GPUI) Plan

The C++17 TUI implementation was archived to `archived/` on 2026-11-18 and qt is being
rebuilt as a Rust workspace with a GPUI desktop UI. Items are checked only when the code
and edge cases are complete and covered by tests or a recorded manual check.

The parity checklist below comes from a full inventory of the archived code (2026-11-18).
Items marked *(unwired)* exist in the C++ code but were never enabled in the shipped
binary. Items marked *(gap)* were promised by help text or docs but not implemented.
TUI-only behaviour (terminal rendering, Kitty images, SIGWINCH, OSC progress, `/hotkeys`,
`onTerminalInput`) is out of scope. Decisions (2026-11-18): parity targets the shipped binary plus Pi behaviours it left unwired (auto-retry, auto-compaction, overflow recovery, OAuth refresh). Dead code (`web_core` contracts, the index
`run_service` MCP server, hidden `--inspect-*`/file-op developer flags) is not ported.

## Milestone 1: Foundation (done)

- [x] Workspace layout: `qt-core` (no GPUI), `qt-app` (GPUI via `gpui-kit` 0.10), `qt-cli`.
- [x] Agent home compatible with archived qt (`~/.qt`, `QT_CODING_AGENT_DIR`, settings/auth preserved, auth 0600).
- [x] Providers: Anthropic Messages; OpenAI-compatible chat completions (OpenAI, OpenRouter, Ollama).
- [x] Model discovery per provider.
- [x] Tools read, bash, edit, write, grep, find, ls with Pi schemas and limits.
- [x] Agent loop with cancellation; history sanitising.
- [x] System prompt with AGENTS.md/CLAUDE.md discovery.
- [x] Pi v3 sessions (linear replay, resume, listing).
- [x] Desktop UI: sidebar, model/thinking pickers, streamed markdown, tool cards, diffs, keys dialog, themes.
- [x] Desktop tool transcript compaction: shorten oversized completed tool cards outside the newest 48 rows, including during live runs and when reopening or paging through a thread. Honor the legacy per-tool allowlist and keep full tool results in session history and thread review.
- [x] Open the newest thinking block by default and collapse older blocks as new thinking arrives. Keep explicit open and closed choices while streaming and retain choices on completed blocks across paging and transcript reloads.
- [x] `qt-cli` print mode.

## Integration (wave 1 libraries → runtime)

Wave 1 (2026-11-18) delivered the libraries below as tested code; these wiring steps are what
remain before the checked items are visible in the app and CLI.

- [x] Engine reads workspace policy, bash and web options, mutation policy and image resize from settings and passes them to tools.
- [x] Engine builds the system prompt from `resources::load_resources` (skills, SYSTEM.md, APPEND_SYSTEM.md, shellPath).
- [x] Composition root (`qt-runtime`) registers index tools + service, MCP manager + tools, llama provider, memory and extensions for app and CLI.
- [x] Pluggable provider backends in qt-core so `llama` (qt-llama) is dispatched by `provider::stream`.
- [x] Settings migration from milestone-1 `ollama` provider id to `ollama:local`.

Wave 2 (2026-11-18) added these as tested libraries, not yet wired into app/CLI: subagents
(definitions, tool, persistent workers), memory recall/rendering/capture/prehandler/tools/CLI+RPC
handlers, Dreaming/research/verifier/post-processing, extension packages and `ExtensionUi`,
core slash registry, prompt history, user bash, `@file`, JSON event serialiser.

## Milestone 2: Harness and sessions

- [x] Session entry types: model_change, thinking_level_change, session_info (name), label, branch_summary, compaction, custom_message, custom, bashExecution/custom message roles; v1/v2 → v3 migration; strict validation; stats (tokens, cost, per-model).
- [x] Tree: branch, branch_with_summary (model-backed), labels, get_tree, build context from any leaf; GUI tree view (`/tree`). (Verified end to end 2026-11-18.)
- [x] Fork (from a user message), clone, new, switch, import, missing-cwd prompt; `parentSession` header. (Verified end to end 2026-11-18.)
- [x] Session catalog: id-prefix resolution, `--session`, `--fork`, `--continue`, `--resume` (GUI picker), `--no-session`, `--session-dir` / `PI_CODING_AGENT_SESSION_DIR` / `sessionDir`. (Verified end to end 2026-11-18.)
- [x] Compaction: Pi summary prompts, cut point, split-turn prefix summary, iterative update, read/modified file tracking, `compaction` entry, replay injection; manual `/compact [instructions]`.
- [x] Auto-compaction on threshold *(unwired)* and overflow recovery (compact + retry once, Pi).
- [x] Compact at the threshold before continuing a tool or queued turn. Keep the summary and completed tool results in the next request. Retry summaries with reasoning enabled when the provider requires it. Clear the stale context count until the next provider measurement.
- [x] Context-overflow detection (phrase list + usage checks).
- [x] Auto-retry with exponential backoff for transient errors *(unwired)*; provider retry settings, Retry-After.
- [x] Reasoning-only output-limit turns (model spends the whole `maxOutputTokens` budget on thinking and returns no text or tool call) are continued up to twice, then warned. The transcript explains the limit with the newest thinking block open by default (Pi ends the turn silently).
- [x] Steering / follow-up / next-turn queues with `steeringMode` / `followUpMode`; queue events; Enter-while-running steers. (Verified end to end 2026-11-18.)
- [x] Parallel tool execution for non-destructive batches *(unwired)*.
- [x] Hooks pipeline: before_agent_start, context, model-context augmentor, before_provider_request/payload, after_provider_response, tool_call (block), tool_result (rewrite), before_compact, session lifecycle events.
- [x] Save points / deferred runtime changes during a turn; active tool set persisted (`tools-config` entry). (Verified end to end 2026-11-18.)
- [x] Goals (`/goal`): objective, token/time accounting, continuation prompt. (Verified end to end 2026-11-18.)

## Milestone 3: Prompt resources

- [x] Skills: discovery roots, SKILL.md + root `*.md`, frontmatter, ignore files, collisions; `<available_skills>` prompt block; `/skill:<name>` (`enableSkillCommands`).
- [x] Prompt templates: roots, frontmatter, argument expansion (`$1`, `$@`, `$ARGUMENTS`, `${@:N:L}`, `{{args}}`), exposed as slash commands.
- [x] SYSTEM.md / APPEND_SYSTEM.md (project and agent home), `--system-prompt`, `--append-system-prompt`.
- [x] Runtime metadata section (shell, timezone, network, permissions), workspace-policy text.
- [x] Themes: JSON theme files (51 tokens), discovery roots, live reload; mapped onto the GPUI theme.

## Milestone 4: Providers and models

- [x] OpenAI Responses API (reasoning replay, encrypted content, prompt cache key/retention, session headers).
- [x] openai-codex subscription (JWT account id, Codex endpoint and headers).
- [x] Azure OpenAI Responses.
- [x] Chat-completions compat matrix (store, developer role, max-tokens field, thinking formats, routing, provider hosts).
- [x] DeepSeek inline tool calls: recover complete calls when tools are offered, retry malformed calls through the existing retry path, and preserve ordinary text and structured calls. Verified with a mock provider and the desktop transcript on an isolated display.
- [x] Anthropic extras: OAuth (Claude Pro/Max) headers and tool-name mapping, betas, adaptive thinking, 1h cache TTL.
- Out of scope (decision 2026-11-18): Google/Vertex, Bedrock, Mistral and the Copilot device flow were serializer-only or unwired in the shipped binary.
- [x] Built-in model catalog (providers, ~77 models, context/max tokens/pricing/thinking maps); `models.json` overrides incl. `!command` keys; cost calculation incl. service tiers; thinking levels minimal/xhigh with clamping.
- [x] OpenRouter extras: pricing/metadata, disk cache, credits; image-generation models.
- [x] Honor OpenRouter's published reasoning efforts and mandatory reasoning in model pickers, cached discovery, and request construction. Use provider defaults when effort is fixed, and apply the same model-specific rules to both subagent runners.
- [x] Use advertised thinking defaults for threads and subagents without an explicit choice. Preserve explicit session, configuration, and launch choices, including `off`, across model discovery and session replay.
- [x] Auth: OAuth PKCE login with localhost callback (anthropic, openai-codex), token refresh *(gap in C++)*, `/login` `/logout` GUI, env-var table (~28 providers), legacy auth.json shapes, `--api-key`. (Verified 2026-11-18 against mock OAuth and provider endpoints; the real Anthropic/OpenAI token endpoints were not called.)
- [x] Ollama management: instance CRUD, status, running, info, pull, load/unload, delete (GUI panel).
- [x] Generic OpenAI-compatible endpoints in the Ollama config: `kind: "openai-compatible"` entries use `GET /v1/models` discovery and provider ids `openai-compatible:<id>`; Ollama-only management actions are hidden in the panel.
- [x] Generate images with generic OpenAI-compatible models that advertise image output without text output. Send the latest text prompt to `/v1/images/generations`, preserve ordinary chat routing, and show returned images live and on session replay. Verified with a mock provider and the desktop app on an isolated display.
  - [x] Verified live PNG generation in Qt with Plex `flux3-klein` on the Radeon AI PRO R9700. An AMDGPU reset left the image worker stuck during decoding. Restarted the worker and enabled 512×512 GPU VAE tiling for 1024×1024 output.
- [x] Accept image inputs with generic OpenAI-compatible models and attach image paths pasted into the desktop composer. Honor discovered image input for chat, send the latest prompt with its attachments to multipart `/v1/images/edits` for image-to-image models, and keep text-only image generation. Verified on Plex that `qwen4` describes a pasted test image and `flux3-klein` edits it.
- [x] Show the full assistant image at its original aspect ratio and let users copy and save it from both live and reopened transcripts. Verified on an isolated X11 display by reopening the live Plex edit, reading the copied image from the system clipboard, and saving the original image bytes to a file.
- [x] Attach an assistant image to the current prompt from live or reopened transcripts. Preserve the draft text and existing attachments, and reuse the normal image preparation and edit request path. Verified by attaching a reopened image and submitting a second live Plex edit.
- [x] Image handling: dimension sniffing, EXIF orientation, resize to 2000×2000 / 4.5 MiB, `images.autoResize`. (Verified end to end 2026-11-18.)
- [x] In-process llama.cpp via a `qt-llama-sys` crate building the PrismML fork (Vulkan/CPU verified on Linux 2026-11-18: discovery, contextWindow, GPU offload, generation through qt-cli); settings.llama, offload planning, GGUF discovery, tool-call parsing, embeddings, `/llama` panel.
  - [x] `/llama` archived parity: `grammar inline|file|off` runtime override with safe path resolution (shown by `grammar show` and `status`), `run instruct` 8-round framework tool loop (128 tokens/step, repeat suppression, archived lines), `gpu` `useMmap`/`useMlock` and archived errors. Verified with qwen2.5-3B on CPU (`QT_LLAMA_COMMAND_TESTS=1`, `crates/qt-runtime/tests/llama_commands_native.rs`).

## Milestone 5: Tools

- [x] Workspace path policy: `workspaceRoot`, `allowExternalFilesystemAccess` (global only; project may narrow), applied to all path tools and bash cwd; prompt text.
- [x] Tool aliases and argument normalisation (`read_text`, `file_path`, `old_string`, …); `--tools` / `--no-tools` / `--no-builtin-tools`; `/tools` toggles; mutation approval queue.
- [x] Extras: read repeated-read guard and image resize; edit `replace_all` and NFKC fallback; grep `output_mode`, `head_limit`, `offset`, `multiline`, `type`, `hidden`, `no_ignore`; find `type`/`directories`; ls `recursive`/`depth`/`ignore`; bash `timeout_ms`, `workdir`, details fields, streaming.
- [x] New tools: append_text, apply_patch (Codex envelope), clipboard, complete_path, package_manager (plans only).
- [x] Web tools: web_fetch, web_search (DuckDuckGo), web_run (stateful batched browser); public-URL policy; `PI_OFFLINE` / `--offline`.
- [x] `!cmd` / `!!cmd` user bash with session entries.
- [x] `@file` arguments and mentions (inline `<file>`, images), path autocomplete.

## Milestone 6: Project index

- [x] Background scanner (gitignore-aware, fingerprints, 30 s rescans), SQLite + FTS5 store under `agent_home/index/<hash>`.
- [x] Build metadata (CMake, Make, Ninja, qmake, waf, PlatformIO), compile_commands generation, include graph.
- [x] C/C++ code index (classes, methods, functions, call graph) and tree-sitter metadata.
- [x] Model tools: symbol, analyze_file, references, build_context, search_index, `index` router.
- [x] Router operation groups: core, code, fs, git, build. (Decision 2026-11-18: serial, debug, rtos, fetch and util groups are not ported.)
- [x] `/index` panel.
- [x] Rust and TypeScript/JavaScript code index (qt extension, 2026-11-18; verified on this repo and `reference/pi`). Acceptance:
  tree-sitter grammars for Rust, TypeScript, TSX and JavaScript (`.rs`, `.ts`, `.tsx`,
  `.mts`, `.cts`, `.js`, `.jsx`, `.mjs`, `.cjs`); type symbols (Rust struct/enum/union/trait/type,
  TS class/interface/enum/type alias) with a `kind`; functions and methods (Rust `impl`
  and trait methods qualified as `Type::method` under the file's module path; TS class methods,
  exported/top-level arrow functions); call edges from function bodies; tree-sitter trees for
  `index.ast`; dependency/build outputs (`target/`, `dist/`, `node_modules/`, `.next/`,
  minified bundles) skipped; existing C/C++ results unchanged; stores from earlier builds still open.

## Milestone 7: Subagents and MCP

- [x] Agent definitions (frontmatter, built-in scout/planner/reviewer/worker, user/project scope, trust). (Verified end to end 2026-11-18.)
- [x] `subagent` tool: single, parallel, chain; child `qt-cli --mode json` processes; depth limits. (Verified end to end 2026-11-18.)
- [x] Persistent workers: spawn/send/follow_up/wait/interrupt/list, storage, mailbox, completion events, restart recovery, fork snapshots. (Verified end to end 2026-11-18.)
- [x] MCP client: config files and merge order, stdio / streamable-http / sse, sampling, proxy tools `mcp_<server>_<tool>`, resource tools, stderr log; `/mcp` panel.

## Milestone 8: Modes and CLI

- [x] JSON event mode (`--mode json`), Pi event shapes, exit codes.
- [x] RPC mode (all commands and events, extension UI requests).
- [x] Full CLI flag set (model, thinking, tools, skills/templates/themes toggles, `--no-context-files`, `--list-models` table, `--export`, `--offline`, logging flags/env).
- [x] Desktop app (`qt`) takes the archived interactive flag set through the shared parser (`qt_runtime::cli_args`): every runtime flag as in `qt-cli`, `--cwd`, session flags, headless-only flags refused with a pointer to `qt-cli`, messages / `@file` / piped stdin sent as the first prompt, archived startup warnings (package updates, Anthropic subscription auth) in `Runtime::diagnostics()`.
- [x] `qt` command-line messages run like typed composer lines (`Workspace::submit_startup_lines`): built-in, extension, template and skill slash commands, `!` / `!!` user bash and prompts, in order; plain messages behind a running turn queue as follow-ups, commands and `!` lines wait for the run / bash before them, an abort returns unsent lines to the composer. Verified on Xvfb 2026-11-18 (`/model ollama:local/qwen3.5:9b` + prompt; prompt, prompt, `/name`, `!echo`, prompt in order). Gap: a slash command whose work is asynchronous (`SlashOutcome::Task`, extension commands that start runs later) does not hold back the lines after it.
- [x] Subcommands: `install/remove/update/list` packages, `config`, `memory`.
- [x] Startup migrations (oauth.json, sessions dir, tools→bin, commands→prompts).
- [x] Logging (`--log-file`, `--log-stderr`, `--log-level`, `QT_LOG_*`).

## Milestone 9: GUI equivalents of interactive features

- [x] Command palette / slash commands with autocomplete (all built-ins listed in the inventory).
- [x] `/settings` panel, `/session` and `/status` info, `/context` inspector, `/export` (HTML + JSONL), `/share` (gist), `/copy`, `/name`, `/changelog`, `/scoped-models` / `enabledModels`, model refresh. (Verified end to end 2026-11-18.)
- [x] Image paste and drop into the composer; prompt history (`history.jsonl`) with Up/Down; external editor.
- [x] Status line (archived footer: cwd + git branch + session name, `(provider) model • thinking`, OpenRouter credits every 5 min), startup diagnostics as notifications, 5 s memory review notification, live compaction/branch markers after compactions outside the view's runs, `terminal.promptHistoryLimit` in Settings, per-session `promptHistory` header (every submitted line). Verified on Xvfb 2026-11-18. Extension commands can call `ctx.compact()` (their compaction hooks run on the waiting thread; 2026-11-18). Gap: `input` hooks run on the UI thread, so an input-hook compaction (astra-auto-compact) blocks the window while it summarizes and its marker only appears on the next transcript reload (the prompt starts before the reload listener runs); needs `workspace/subsystems.rs` to run input hooks off the UI thread.
- [x] HTML export renderer.
- [x] Appearance zoom and fonts in Settings: a zoom slider (50–200 %, 5 % steps) that scales the whole rem-based UI live, plus UI and code font family pickers (installed fonts, or the default). Stored as `gui.zoom`, `gui.fontFamily`, `gui.monoFontFamily` in the global `settings.json` (defaults remove the key; out-of-range or malformed values fall back), applied at startup and kept across theme switches. Unit tests cover parsing/clamping/writing and the picker items; verified on Xvfb 2026-11-30 (startup 150 %, live drag to 90 % saved on release, interface font picked from the searchable list).
- [ ] Projects and threads in the desktop sidebar (qt addition modelled on the ChatGPT/Codex desktop apps, 2026-12-01).
  Acceptance: project folders kept in `<agent home>/projects.json` (`qt_core::projects`: add,
  remove, malformed file tolerated, canonical dedup) with the launch folder added
  automatically; the sidebar lists each project with its threads (sessions for that folder,
  most recent first, "Show all" past eight), collapse/expand, a per-project new-thread button,
  "New project" (folder typed or picked, see below) and remove (not for the shown project or one with
  running threads; sessions kept); opening a thread of another folder builds that folder's
  runtime off the UI thread and shows it; switching threads or projects leaves a running
  thread running (spinner, "Active" section across projects), a thread finished unseen shows a
  dot, and reopening a running thread re-attaches its live events (the reply streamed while
  away is replayed). Each running thread row has a live status line ("Thinking · 12s",
  "Running $ cargo test · 1m", "Editing src/main.rs", "Compacting", "Retrying (2/3)",
  "Waiting for your input"), the sidebar ticks each second while anything runs, project rows
  show "n running" (spinner or warning when collapsed), and a run that ends while its project
  is not on screen leaves the thread unread (verified on Xvfb 2026-12-01). Subagents
  running for a thread are listed under it as a collapsible tree (chevron on the thread row;
  the folded row shows "n subagents"): children of `subagent` calls in flight (read back from
  the tool's progress text with `qt_subagents::parse_progress`; agent, status mark, latest
  output line) and active persistent workers of the thread's coordinator
  (`SubagentCoordinator::workers`; name, agent, task). A thread whose run ended but whose
  workers run is listed under Active with "1 subagent running". Verified on Xvfb 2026-12-01
  with a scripted OpenAI-compatible stub (parallel scouts streaming, completion marks, fold,
  a persistent worker under an idle thread, cleared on completion). Unit tests cover
  the store, listing, reply mirror and activity text. Verified on Xvfb
  2026-12-01 with `ollama:local/qwen3.5:9b`: two projects, new thread in the second folder
  while the first ran ("Active" spinner), switch away and back mid-reply, unread dot after a
  background finish. Gaps: the folder picker was not exercised on Xvfb (no portal); one
  llama.cpp backend per project runtime; not verified on macOS or Windows.
- [ ] Project instructions and files; thread rename, pin, archive and move (2026-12-01).
  Acceptance: `projects.json` records per-project `instructions` and `files` (relative to the
  folder or absolute) and per-thread `pinned`/`archived` flags keyed by session id, and edits
  of one keep the others; every thread of the folder gets `# Project Instructions` appended to
  its system prompt and readable files (UTF-8, cut at 100 KiB with a note) added under
  Project Context, read at each request so edits apply from the next message (missing or
  binary files are skipped). A "New project" dialog (sidebar "+ New project" and header
  button) takes the folder (typed path or picker; missing, non-folder and already-added
  folders are refused in the dialog), an optional display name (`name` in `projects.json`,
  blank or the folder name clears it), instructions and files, then opens the project with a
  new thread. Each project row has a settings (gear) button and a "Project settings…" menu
  item with the same dialog (folder fixed; name, instructions textarea, file list with
  size/missing status, add by path or picker, remove). Verified on Xvfb 2026-12-01: create
  with name/instructions/files, refusals, edit, clearing the name. Each thread
  row has a menu: Rename (shown, background or saved thread), Pin/Unpin (pinned first, star),
  Archive/Unarchive (hidden under a collapsible "Archived (n)" per project; archiving the
  shown thread opens a new one), Move to project (rewrites the session header's `cwd`,
  refused while the thread runs, then opens it in the target project). Unit tests cover the
  store, prompt context, rename and move.
- [ ] Background threads keep their own memory, extension and subagent bindings (2026-12-01).
  Acceptance: hooks run through a session-scoped `Hooks` handle (`Hooks::for_session`,
  `hook_session()`), tools get `ToolContext::session_id`; memory captures one bridge per
  conversation (interleaved runs become separate episodes under their own session, unique
  turn indexes, foreground while any run is active); extension calls made inside a thread's
  hooks act on that thread (`ThreadHosts`), others on the shown thread; each thread keeps its
  subagent coordinator and workers until it shuts down; runs that extensions or worker
  completions start carry their session id and are pumped in that background thread; extension
  dialogs from a background thread wait until it is shown, and the thread is marked "needs
  input" (warning icon, listed under Active). Unit tests cover hook scoping, concurrent
  memory capture and host routing. Gap: subprocess (JSON-RPC) extension calls arrive outside
  hooks and act on the shown thread.
- [x] Project and thread regression fixes. Concurrent project and thread saves preserve both
  edits; failed moves and archives keep the selected thread; removing a project releases its
  runtime. Persistent workers survive thread switches and deliver to their parent, hidden
  projects defer their extension dialogs, and Dreaming waits for overlapping runs to finish.
  Verified with regression tests for concurrent writes, runtime shutdown, and Dreaming, and
  with a mock provider on Xvfb for worker completion, dialog deferral, failed archive and
  move, and project removal.

## Milestone 10: Extensions

- [x] Discovery (`-e`, `.pi/extensions`, agent home, packages with filters), manifest v1, `package.json` `pi.extensions`.
- [x] Rhai script runtime (decision 2026-11-18, replaces AngelScript; `.rhai` files) with the same host API (`pi.*`, `ctx.*`), lifecycle events, commands, tools, flags, providers, resources, step budget and source limits.
- [x] Subprocess JSON-RPC transport.
- [x] `ctx.ui.*` dialogs and status/widgets/header/footer/working indicator mapped to GPUI; message renderers, shortcuts, autocomplete providers, custom components.
- [x] `/extensions`, `/skills`, `/prompts`, `/themes` package toggles; `/reload`.

## Milestone 11: Governed memory

- [x] Review inbox usability. Acceptance: lead with the full memory under review, the
  decision, proposed changes, reasons, evidence and blockers. Show concise queue entries.
  Let reviewers inspect source and related memories and return to the same review.
  Retain detailed diagnostics on demand and preserve action previews and confirmation.
  Verified on Xvfb with a disposable store, including linked memory navigation, original
  conversation and file inspection, returning to the queue, and confirming an approval.

- [x] Memory evaluation fixes. Acceptance: Unicode lexical searches match relevant records,
  symbol-only queries never become browse requests, and explicit browsing still works.
  Linked worktrees share repository identity while retaining branch boundaries and access
  to previously path-keyed records. Recovery finds outstanding captures and receipts beyond
  10,000 events without replaying completed work. Archive migration tests run in a fresh
  checkout. Avoid silently enabling model-assisted recall while honoring configured models.
  Verified with scoped migration, rendered recall, restart and model selection tests.
  The pre-handler benchmark gap below remains open for users who opt into a selector.

- [x] SQLite store with migrations v1–v7 and triggers; domain model, scopes, governance transitions, audit.
- [x] CRUD with secret redaction; capture/ingestion worker with spool and dedup; post-processing. (Verified end to end 2026-11-18.)
- [x] Recall: lexical (FTS5 + hashed similarity), graph, dense (embeddings, indexer jobs), code; RRF fusion; explanations (Code recall verified end to end 2026-11-18: persisted index snapshot, pinned FTS lexical provider, `code_bm25`/`code_graph` in CLI/RPC explain, dashboard and injected context.)
- [x] Context rendering envelope and placement; pre-handler child protocol. (Verified end to end 2026-11-18.)
- [x] Recall relevance fixes (qt change from archived behaviour, 2026-11-18; motivated by the Agent Memory Benchmark; context budget default raised to 4000 tokens).
  Acceptance: lexical candidates ordered by BM25 before scope; the lexical score is the BM25
  score relative to the best candidate (the hashed-token similarity no longer counts twice);
  scope closeness weighs into the score instead of being the primary sort key; English stop
  words are left out of the FTS query (unless the query is only stop words); recall drops
  lexical matches far below the best one; long memories are excerpted around the query to fit
  the context budget instead of being dropped. Measured with PrecisionMemBench and LoCoMo
  evidence recall before/after; existing recall, context and coordinator tests updated.
- [ ] Pre-handler pre-search and gather + condense (qt addition, 2026-11-19).
  Acceptance: with a pre-handler child available, `memory.prehandler.preSearch` (default on)
  first asks the pre-handler model for up to three keyword queries (own child task, GBNF
  grammar and `memory-presearch-v1` prompt; the child sees the conversation only, no
  memory), and recall fuses the results of the user's message and those queries by RRF;
  `memory.prehandler.gather` (default on) hands the pre-handler up to `gatherLimit` (default
  16, 1 to 64) candidates instead of four, sized to fit its input budget, and the selected
  memories share the whole context budget. Failed or malformed pre-search output only leaves
  a diagnostic. Without a runner both are skipped. Projects may turn either off or lower the
  limit, not broaden them. Local (`llama/`) pre-handlers are capped at 6000 input tokens so
  the prompt fits the child's 8192-token context. Implemented and tested; gap: on the
  benchmarks (3B local pre-handler) no variant beats recall without a pre-handler.
  LoCoMo 300-question recall_any: no pre-handler 0.787, both on 0.740 (5.3 s), pre-search
  only 0.757, gather only 0.713, neither 0.693. PrecisionMemBench passes: no pre-handler
  29/77, gather only 30/77, neither 28/77, pre-search only 23/77, both 19/77 (pre-search
  adds context and lowers precision). Needs a better selector model or prompt before the
  defaults are worth their latency.
- [x] Review workflow (kinds, actions, batches, backup/restore, stats).
- [ ] Dreaming, web research, auto_validate verifier. (Full cycle verified with real Dream and verifier children on a local llama model and a stubbed research child; gap: the real research child has not been run against public web search/fetch.)
- [x] Skill import, offline qtmem import, export/prune/scrub.
- [x] Memory tools, `/memory` panel incl. review inbox, settings, `qt memory` CLI, RPC actions. (Verified end to end 2026-11-18.)
- [ ] Optional capture model and editable memory child prompts (qt addition, 2026-12-04).
  Acceptance: `memory.capture.model` (default null: keyword extraction as before) runs an
  isolated, tool-less capture child (`QT_MEMORY_CAPTURE`, `memory-capture-v1` JSON protocol,
  GBNF grammar for local models) over each captured episode; its validated candidates
  (at most 8, known types, confidence ≥ 0.6, redacted, tagged `capture:model`) are stored
  as reviewable capture candidates in place of the keyword ones. `memory.capture.timeoutMs`
  (60000), `maxModelInputTokens` (6000) and `failOpen` (true: fall back to keyword
  extraction when the child fails or its output is rejected) bound it; every run leaves a
  `memory_capture_receipt` event. `memory.prehandler.systemPrompt`,
  `memory.prehandler.preSearchPrompt` and `memory.capture.systemPrompt` (null: built-in
  prompt) replace the child system prompts and enter the pre-handler config hash; projects
  may not change the capture model or any prompt. The memory settings editor lists the
  capture model, its limits, and each prompt in a multi-line editor showing the effective
  prompt with Save and Reset to default. Tests cover settings parsing/validation/project
  rule, the capture protocol, runtime capture with a stub runner (success, rejected output
  with and without fail-open), prompt overrides reaching the child arguments, and the
  editor model; the editor is checked on Xvfb. Implemented and tested; verified on Xvfb
  2026-12-04 (capture rows, `custom`/`built-in` state, editor with the prompt in effect,
  Reset to default removed the key from `settings.json`). Gaps: the capture child has not
  been run against a real local or remote model (only a scripted runner), and typing a new
  prompt into the editor was not driven on Xvfb (Save goes through the same validated path
  as Reset, which is unit-tested).
- [ ] Memory management actions (qt addition, 2026-12-04).
  Acceptance: model-facing tools `memory_show` (one memory of the current repository scope
  with its revision history) and `memory_list` (browse by text, type, statuses, tags, with
  limit/offset; no access-count side effects) cover only the current repository scope (the
  exact scope plus its branch and repository ancestors; never project or global-user
  memories), `memory_update` (edit content, type, confidence and
  add/remove tags of an exact-scope memory; content/type only while `candidate` or
  `hypothesis`; terminal statuses refused; reserved `type:`/`source:`/`security:` tags kept
  in step; audited revision) and `memory_supersede` (governed `superseded_by` transition
  with reason). Update and supersede require a reason and honour the mutation approval
  queue. Shared logic serves the tools, `/memory show|list|update|supersede` (with
  completion) and RPC `memory` actions `show`, `list`, `update`, `supersede` (mutations
  need `confirm=true`). Tests cover each surface. Gap: no dedicated sections in the GUI
  `/memory` panel yet (the subcommands work from the composer).
- [x] Dashboard as a native GPUI window (replaces the ImGui/WASM browser dashboard).
- [x] One memory scope per working tree across front ends: app, `qt-cli` print/json/rpc and `qt memory` all use `workspace_memory_scope(cwd)` (session-free exact scope), so RPC/print/tool memories count in every session's `/memory status`, inbox, dashboard and the CLI; stores with per-session exact scopes of the same tree are folded in on open. Acceptance: `qt-cli/tests/memory_scope.rs` (RPC remember → second RPC session and `qt memory status/recall` from root and subdirectory), `qt-memory/tests/runtime.rs` adoption test. Gap: not re-checked in the GUI on Xvfb (the app uses the same `qt-runtime` path as RPC).

## Platform

- [ ] Desktop launcher registration. Acceptance: Settings adds qt to the current
  user's launcher on Linux, macOS and Windows without elevation. The entry uses
  the packaged qt artwork and launches a usable qt installation. Repeating the
  action reuses the launcher location and reports errors in the app. Verified on
  Linux with Xvfb and GIO. Windows shortcut code cross-checked and macOS source
  bundle layout checked. Native launcher checks on macOS and Windows remain open.
- [ ] CI on Linux, macOS, Windows (`.github/workflows/ci.yml`, not run yet).
- [ ] Packaging (macOS `.app`, Windows MSI, Linux AppImage/Flatpak).
- [ ] Manual GUI verification on macOS and Windows.

## Project IDE (qt extension)

- [x] Integrated project editor. Acceptance: project and thread navigation stays primary;
  each project can open an editor with the thread or on its own, browse files and
  use keyboard quick open. Text tabs and edits survive project and thread switches.
  Saves preserve the file's line endings and refuse to overwrite changed disk content.
  Clean open files reload on disk changes; dirty files keep their edits and show conflicts.
  Explicit context handoff adds a file or selected text to the current draft. Read-only thread
  review shows recorded tool diffs separately from Git working-tree changes.
  Verified on Linux/Xvfb with file quick open, save, clean reload, dirty conflict,
  draft/context restoration across thread switches and project moves, and both review views.
  The file editor supports existing UTF-8 files up to 2 MiB.
- [x] Project IDE layout. In Split, the file tree and code editor share the upper pane
  and the agent thread spans the pane below. The file tree scrolls independently
  and its draggable divider retains the chosen width within each open project.
  Verified with a 100-file project on Linux/Xvfb, including at the minimum window size.
- [x] Project IDE docking. The project sidebar and every divider in Split can be
  dragged. Files, Editor, and Agent can move by dragging their tabs to a panel
  edge or into its tab group.
  Reorganizing panels keeps open files and the thread draft, and switching views
  or projects retains the Split layout of each open project.
  Verified on Linux/Xvfb with divider drags, edge docks, tab groups, view and project
  switches, retained edits and drafts, and layout reset.
- [x] Editor highlighting and cross-references. The project editor highlights Rust, C/C++,
  JavaScript, TypeScript/TSX and mapped project-document languages locally, without a
  language server. Search indexed project symbols and jump to source.
  From an editor caret, offer go-to-definition, references and navigation back.
  Use rust-analyzer for semantic Rust results, including dirty buffers, when
  available. Identify approximate index results and literal occurrences separately.
  Verified on Linux/Xvfb with Rust, C++, and TypeScript highlighting, symbol lookup,
  definition and back navigation, and real rust-analyzer references that include
  an unsaved call and distinguish same-named functions. Checked the labeled text
  fallback with rust-analyzer unavailable.

## Novel workspace (qt extension beyond Pi)
- [x] Writing workspace. Opt in per project, create portable Markdown scenes, navigate,
  reorder, edit wrapped prose, track counts and targets without changing coding defaults.
- [x] Editorial assistance. Offer selection-aware modes with read-only critique, voice
  guidance, reviewable word changes and recoverable snapshots.
- [x] Story intelligence. Maintain sourced story notes with approval states, summaries,
  character profiles and search across the manuscript.
- [x] Continuity. Query character knowledge at a scene, track chronology and open threads,
  flag conflicting claims with sources and distinguish plans from established facts.
- [x] Planning. Offer cards, outline, arcs, pacing and isolated alternative drafts.
- [x] Publishing. Compile ordered prose with front matter to Markdown, DOCX, EPUB and PDF.

Verified on Linux/Xvfb with novel creation, wrapped editing and saving, word counts,
dragged corkboard order, individual accepted and rejected changes from a fixture
reply, fact approval, snapshot creation, interrupted-restore recovery and EPUB export.
All four publication formats exercised in tests, including local LibreOffice for PDF.
The continuity checker uses recorded facts and scene metadata. Prose interpretation
and suggested summaries are assisted by the selected model and reviewed by the author.
