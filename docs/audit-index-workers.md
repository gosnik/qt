# Project index, subagents and MCP audit

Register IDs below follow the order of the checked items in PLAN milestones 6 and 7.
Source inspection and existing evidence only. This audit did not run a new desktop
or change code. The P3/P4 desktop checks are narrower than the full historical
milestone claims.

| ID | Source and evidence | Assessment and limits |
|---|---|---|
| M6.1 | `qt-index/src/service.rs` ServiceOptions::in_agent_home, BackgroundService; `scan.rs`, `gitignore.rs`, `store.rs` | Default 30 s scans, fingerprints and SQLite/FTS snapshot, stale-on-load status. Tests cover ignored directories and snapshot round trip. P4 index rescan screenshot is a small fixture, not a sustained large-tree timing check. Fingerprints above 1 MiB report unindexed. |
| M6.2 | `qt-index/src/build/` (cmake, make, ninja, qmake, waf, platformio), `compdb.rs`, `ops/build.rs` | Metadata and include graph paths exist; generated compile_commands output is configurable. P4 desktop evidence does not exercise each build system or invoke external build generators. |
| M6.3 | `qt-index/src/code_index.rs`, `tree_sitter_meta.rs`, `syntax_index.rs` | C/C++ class/method/function and call extraction and tree artifacts exist. Call edges are syntactic approximations, not compiler resolution. Workspace log covers classes_methods_functions_and_calls and tree artifact reuse. |
| M6.4 | `qt-index/src/tools.rs`, `ops/mod.rs`, `ops/code.rs` | Direct tools and index router registered with schema validation. P4 `sdk/check-mcp-index.py` observed symbol, analysis, references, search and rescan. Build-context and every router operation were not individually exercised in that desktop run. |
| M6.5 | `qt-index/src/ops/{core,code,fs,git,build}.rs`, `ops/mod.rs` | Listed groups present. PLAN explicitly excludes serial/debug/rtos/fetch/util. No new end-to-end coverage of mutating operations. |
| M6.6 | `qt-app/src/services/panels.rs::index`, `qt-runtime/src/index_commands.rs` | Shared Index panel exposes status, rescan, query modes, AST via operations. P4 screenshots under `target/redesign/p4-mcp-index`; P3 `sdk/check-code-navigation.py` covers source navigation and stale rejection. |
| M6.7 | `qt-index/src/syntax_index.rs`, `grammar.rs`, `code_index.rs::dependency_or_generated_reason`, `ops/code.rs::ast_payload` | Rust and TS/JS parsing, qualified methods, call edges, cached syntax tests present. P4 TS and P3 TS/Rust navigation exercised. These do not qualify every extension or grammar construct in the acceptance list. Existing store upgrade test covers older class-kind schema. |
| M7.1 | `qt-subagents/src/definitions.rs` discovery, builtins and overrides; `tool.rs` trust/approval checks | Built-ins and scoped definitions have unit coverage. P4 `sdk/check-subagent-workspace.py` observed project role and trust. Explicit trust remains necessary for project-controlled definitions. |
| M7.2 | `qt-subagents/src/tool.rs` execute, sync_child_request; `runner.rs::ProcessChildRunner` | Single, parallel and chain process execution and depth check present. P4 loopback reviewed and cancelled a child, and checked selected project model. P3 sidebar/activity shows live work. Remote provider or nested scheduling not covered by that desktop run. |
| M7.3 | `qt-subagents/src/coordinator.rs` spawn/send/interrupt/list/wait, persisted events and snapshots; `qt-runtime/src/subagents.rs::reviewed_tool` | Worker integration tests include mailbox, fork snapshot, directory lock/restart recovery and shared budget. The workspace log `target/redesign/bx-workspace-test.log` records a passing 9-test worker target. PLAN notes an intermittent restart test on an earlier run. P3 active rows and P4 reviewed launches cover UI portions, not every persisted recovery path. |
| M7.4 | `qt-mcp/src/{config,client,manager,tools,sampling}.rs`, `transport/`, `qt-runtime/src/mcp.rs`, `qt-app/src/services/panels.rs::mcp` | Config precedence, three transports, sampling policy, dynamic proxy and resource tools exist. P4 `sdk/check-mcp-index.py` used a failed executable, seven stdio tools, reconnect and read of mock://readme. Panel Browse resources requests the first page only; client/manager accept cursors but the panel does not expose nextCursor. HTTP/SSE and real sampling were not desktop-qualified in that run. |

## Follow-up evidence

- P3 indexed navigation is separate from index panel search and from compiler-backed
  navigation. Approximate indexed references should remain labelled as such.
- P4 subagent evidence: `target/redesign/bx-subagents` and
  `sdk/check-subagent-workspace.py`. Session-bound launch permission is rechecked
  after discovery in `SubagentSubsystem::reviewed_tool`; the source also checks
  session identity and active tool registration. A recorded loopback run cannot
  establish external provider quota behavior.
- MCP resource pagination is an observable UI gap. The model-facing list tool
  can pass a cursor, but the desktop resource list discards the next page token.
  Add a paged desktop fixture and separate HTTP/SSE and sampling qualification
  before claiming complete desktop coverage.
- No source or PLAN completion flags were changed by this audit. Historical
  milestone checks remain evidence of their original verification dates.


**Follow-up.** The desktop now exposes the next resource page. Two private stdio servers exercised paging, a page-two read, repeated cursor handling and a server switch on build 01eed7f0. HTTP/SSE and sampling remain separate from that result.

## M6 follow-up

The compiled qt-index unit target passed 65/65 and the tools integration target
passed 13/13 locally. The added extension-matrix test exercises `.ts`, `.tsx`,
`.mts`, `.cts`, `.js`, `.jsx`, `.mjs` and `.cjs` through the actual
analyze_file and index/code.ast routes. The existing Rust integration test covers
qualified impl methods, inbound calls and AST; the C++ router fixture covers
class/method extraction, aliases, AST, build target links and filesystem
operations. Unit coverage includes CMake, Make, Ninja, qmake, waf and PlatformIO
emulation, compile database parsing, and loading/upgrading an older class-kind
store. The tool integration suite also exercises build_context, search and
background service access.

Remaining limits are sustained large-tree scan cadence, compiler-level call
resolution, exhaustive router operation and mutation coverage, and desktop
qualification beyond the recorded P3/P4 fixtures. The index uses syntactic
call edges. No external build generator or network service was invoked.

## Cancelling a resource request

Open the MCP panel and choose **Browse resources**. While a page or read is pending, **Cancel request** releases the panel and tells the transport to cancel that request. Completed pages remain available. Only a successful page consumes the continuation, so retry can use the same cursor. Starting another resource request or reconnecting replaces the receiver. A reply from the old server cannot populate the new list. Hiding the panel alone retains its project-scoped request.

Linux binary `d7f4553fdc52` passed [the private stdio session](../sdk/check-mcp-cancel.py). The server recorded cancellation of the second page and the first read, then deliberately sent late replies for both. The UI kept the first page, retried the same continuation once and displayed fresh resource text. The server subsequently exited during all five read attempts. After the panel showed the failure, reconnect, browse and read succeeded. The next revision also checks cancellation before connection and after the handshake, including on retries. The stdio integration test used a missing executable to distinguish pre-cancellation from an attempted connection.

The integrated Linux binary `15c5bd0f50e4` repeated this check with stdio, streamable HTTP (`--http`) and legacy SSE (`--sse`). Each transport cancelled requests 4 and 6, retried the second page exactly once and recovered after disconnection. HTTP exercised session expiry and SSE used a separate event stream and POST endpoint. All servers were disposable local fixtures.

Cancellation also covers waiting on another caller’s initialization and opening a fresh transport. A gated stdio child held its first caller at initialization. The second caller cancelled within a second and the first returned its page once released. With a legacy SSE server holding its endpoint event for a 60-second timeout, cancellation closed the actual TCP stream within the three-second test limit. The SSE reader is owned from spawn so dropping a partially initialized connection cannot detach it.

## Server model requests

[Compare the two server panels](workspace-examples/mcp-sampling.png). In the MCP dock, hover **Model requests on** for the potential provider cost and the setting to disable sampling. The label describes server permission. A successful reply also requires a working provider and model. Disabling the whole server also shows **Model requests off**.

On Linux binary `f7f3570a779c`, run `python3 sdk/check-mcp-sampling.py target/p5-rc/owner279-qt target/p5-rc/sampling-replay` with Xvfb, ImageMagick and Tesseract. The [test](../sdk/check-mcp-sampling.py) opened the dock through /mcp and read both labels at normal size. Default initialization advertised sampling. A server prompt reached the selected loopback model once with a 12-token ceiling. Its only message was the synthetic prompt. The unrelated project marker was absent. The server received the expected model reply. With `sampling.enabled` false, initialization omitted sampling, the requested method returned -32601 and the provider received no requests. No external credentials were used.
