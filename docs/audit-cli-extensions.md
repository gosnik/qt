# CLI and extensions audit

Register references are the bullets in PLAN.md Milestones 8 and 10, numbered in order below. Evidence distinguishes source inspection from saved runs. No source changes were made for this audit.

| Register | Evidence and limits |
| --- | --- |
| M8.1 JSON | `crates/qt-cli/tests/e2e.rs::json_mode_prints_pi_event_lines_and_exit_codes` exercises event lines and exit status. `target/p5-smoke/rpc.log` records event shapes, not a JSON-mode run. |
| M8.2 RPC | `crates/qt-cli/src/rpc` and `target/p5-smoke/rpc.log`: prompt response and streaming agent events with exit 0. One prompt does not establish all commands or extension UI requests. |
| M8.3 flags | `crates/qt-runtime/src/cli_args.rs::{parse_options,runtime_options}` and tests `runtime_options_carry_every_flag`, `messages_files_flags_and_unknowns`; `target/p5-smoke/help.log` and `version.log` confirm advertised options/version. `qt-cli/tests/e2e.rs::cli_flags_select_models_tools_and_sessions` covers selected effects. |
| M8.4 desktop parser | `qt-app/src/startup.rs::{parse_args,resolve}` and its `shared_flags_messages_and_cwd`, `headless_flags_point_at_qt_cli`, `missing_cwd_defers_only_the_requested_resume`; `qt-runtime/src/initial_prompt.rs::prepare_initial_prompt` combines stdin, files, first message. Missing-file errors abort preparation. |
| M8.5 startup lines | `qt-app/src/desktop/project.rs::poll` drains startup when idle and restores unsent lines on cancellation. `qt-core/src/slash/dispatch.rs` returns `SlashOutcome::Task`, handled separately in `qt-app/src/chat.rs`. The startup barrier now waits for asynchronous slash tasks. Linux b7cca836 verified extension wait, templates, shell visibility, skills, session changes and abort on Xvfb. See PLAN M8 and sdk/check-startup-abort.py. |
| M8.6 subcommands | `qt-cli/src/main.rs`, `qt-extensions/src/packages.rs`, `qt-cli/tests/e2e.rs::memory_and_package_subcommands`; `target/p5-smoke/export.log` verifies export and HTML file. This smoke is not evidence for package mutation. |
| M8.7 migrations | `qt-core/src/migrations.rs::run_startup_migrations` invoked by CLI main; inspect its migration tests for individual cases. Smoke does not exercise legacy migration fixtures. |
| M8.8 logging | `qt-core/src/logging.rs`, `qt-runtime/src/cli_args.rs` flag mapping. Smoke help confirms flags only, not log rotation/output or environment overrides. |
| M10.1 discovery | `qt-extensions/src/loader.rs` and its discovery tests; `qt-runtime/src/runtime.rs::build` constructs `Extensions::load` from runtime options. Explicit paths survive no-extensions. |
| M10.2 Rhai | `qt-extensions/src/script.rs::ScriptRuntime::load` and tests for activation, state and sandbox; `tests/engine.rs::hooks_and_host_calls_against_a_real_conversation` and `hooks_rewrite_tool_input_messages_and_input`. `qt-cli/tests/e2e.rs::extension_tool_and_flag_are_used_in_a_run` exercises model-facing tool and flags. |
| M10.3 subprocess | `qt-extensions/src/subprocess.rs::{launch_plan,invoke}` and `tests/runtime.rs::subprocess_extension_commands_tools_and_events`; round-trip/error tests also in subprocess.rs. |
| M10.4 UI | `qt-app/src/services/extension_ui.rs`, `qt-extensions/src/ui.rs` and `tests/runtime.rs::activation_ui_rebinds_and_old_callbacks_are_revoked_on_reload` cover host binding. The follow-up Bevy run below checks the script presentation contract. |
| M10.5 toggles | `qt-runtime/src/package_resources.rs` and slash handlers in qt-core/qt-runtime implement resource state and reload. No fresh interactive toggle/reload run in smoke. |

## Startup and input contract

Pi `reference/pi/packages/coding-agent/src/main.ts` resolves session cwd before creating services, passes explicit resource paths, unknown extension flags and disable switches into service creation, rejects @file in RPC, and reads piped stdin outside RPC. QT's shared parser preserves unknown flags and collects file arguments separately. `qt-cli/src/run.rs::submit` dispatches extension commands before `Engine::process_input`, then expands templates/skills for the prompt. The e2e `print_mode_runs_extension_commands_input_hooks_and_templates` fixture checks actual loopback requests: /ping and handled input do not reach the model; rewritten input and expanded template do. This matters because checking stdout alone misses accidental extra requests.

Rhai activation happens at load, before command dispatch, and explicit paths remain available with discovery disabled. Pi TypeScript/JavaScript modules are scanned statically in QT (`qt-extensions/src/reference.rs`), so arbitrary Pi module activation code does not execute. This is a concrete compatibility limit for startup hooks and dynamically registered resources. Rhai is a deliberate separate runtime. CLI main rejects @file in RPC before runtime startup, matching Pi main; saved smoke supplies no @file and cannot establish that case dynamically.

## Evidence boundaries

`target/p5-smoke/smoke.py` uses a loopback provider with extensions, tools and memory disabled. Saved print, RPC and export logs prove those narrow paths; the fixture cannot validate extension activation or a full RPC command matrix. `target/redesign/bz-test.log` ends in successful doc tests; use the named e2e/extension tests for individual behavior. No fresh tests or desktop interaction were run during this source audit.

## M8 receipt reconciliation

The following IDs refer to `docs/implementation-register.jsonl` lines 1605–1613. `target/p5-rc/fresh-test.log` contains passing named workspace tests; `target/p5-rc/fresh3-test.log` completed with 1,443 passed, 0 failed and 26 ignored across 87 test-result groups. The local CLI smoke below used the existing `/home/adam/development/qt-e1-verify-01a2ba47/debug/qt-cli` binary with a fresh temporary HOME and QT_CODING_AGENT_DIR, PI_OFFLINE=1, and no remote package source. Binary provenance is the existing build, not a new release build.

| ID | Coverage and remaining limits |
| --- | --- |
| 07f09f8ad24a | JSON e2e `json_mode_prints_pi_event_lines_and_exit_codes` passes in fresh-test; saved p5-smoke uses RPC, not JSON. Covers exercised event sequence and exits, not every event variant. |
| 50233a5d6f7e | Fresh-test passes RPC command decoding, framing, UI dialog round trips and `extension_dialogs_round_trip_over_rpc`; p5-smoke/rpc.log shows prompt response and events. Full live command/event combinations remain unproven. |
| adb526b720f2 | Fresh-test passes `runtime_options_carry_every_flag`, `messages_files_flags_and_unknowns`, `cli_flags_select_models_tools_and_sessions`, `list_models_offline_table`. p5-smoke help/export and the logging check below supplement parsing. Not every flag combination has an end-to-end run. |
| de60139ce017 | Fresh-test passes `startup::tests::{shared_flags_messages_and_cwd,headless_flags_point_at_qt_cli,missing_cwd_defers_only_the_requested_resume}` and related parser tests. The fresh3 suite passed startup warning checks for subscription auth and unpinned packages. Private Xvfb with 8a9cbd56 and sdk/check-startup-stdin.py delivered piped input, @file and the message once each, in order, in one user turn. |
| 6cf93e63048f | Existing M8.5 Xvfb receipts in PLAN and target/p5-rc cover ordered startup, async extension hold, session switching, resources and abort; not rerun here. |
| fd041284dc0f | Fresh-test passes package install/list/remove/config and error/update tests plus `memory_and_package_subcommands`. Scratch CLI installed a local package, listed it, disabled/enabled a skill, showed configuration, skipped local update, removed it and returned memory status. No remote installation/update was performed. |
| 9db77a9fde2d | Fresh-test passes `migrations::tests::migrates_credentials_sessions_binaries_and_commands` and both provider-ID migration tests. Fixture checks credentials, old session placement, binary collision preservation, global/project command migration and second-run idempotence. No real user home was migrated. |
| fac930ce2734 | Fresh-test passes logging environment/flag parsing and formatted file output tests. Scratch CLI `--log-file <tmp>/run.log --log-level debug --version` produced process_start and logging configured lines. The subprocess matrix below covers stderr and environment precedence. |

No register status changes are implied by this audit. See [RPC coverage](audit-rpc.md) for the outstanding targeted cases.

### Logging subprocess matrix

Ten offline subprocess cases passed using the same existing CLI binary and a fresh temporary HOME and agent directory. Each invoked `--version` and checked the `process_start` log marker. No provider was contacted.

- Default and `QT_LOG_STDERR=0` produced no log on stderr.
- `--log-stderr`, `QT_LOG_STDERR=yes`, and the flag over `QT_LOG_STDERR=0` produced stderr logs.
- `QT_LOG_LEVEL=warn` suppressed info logs; `--log-level debug` overrode it and restored them. `--log-level=off` suppressed logs over an info environment setting. An invalid flag level preserved the environment level.
- Colon-separated `QT_LOG_FILE` paths plus `--log-file` all received the marker. With `QT_LOG_LEVEL=off`, the file was not created.


## Bevy script presentation

On Linux build `b3cc2a96`, [the dialog check](../sdk/check-extension-ui.py)
opened a real Rhai component twice. Enter returned “Harbour chosen” and
Escape returned cancellation. Dialog rendering uses the established terminal
component protocol with an 80 × 20 logical size. Callbacks run on the
extension worker. Session disposal and reload release waiting callers.
The same run exercised editor replacement, shortcuts, widget, status,
autocomplete and ordinary questions.

[The message check](../sdk/check-extension-message.py) started with a
disposable session containing a saved turn. It appended custom rows by
shortcut and verified expansion, collapse, visible original content on
failure or absent registration, and hidden-message suppression. The same
checks passed after restart with zero provider POSTs. Renderer input includes
width and expansion. A host call attempted during rendering fails, so passive
history display cannot run a command or open a dialog. Stale callback
generations are rejected. This covers QT's Rhai API. Pi JavaScript components
remain reference material.
