# M8 RPC source audit

Compared `reference/pi/packages/coding-agent/src/modes/rpc/rpc-types.ts` and
`rpc-mode.ts` with `crates/qt-cli/src/rpc/{protocol,session,output}.rs` and
`crates/qt-core/src/events_json.rs`. This is a source audit, with local test
entry points below. A listed test is coverage evidence in source, not a new
execution result.

## Commands

All 29 Pi command names have Rust decoder and dispatch arms. Qt also accepts
`memory` and `subagent` (Qt extensions). Presence alone does not establish
identical semantics. Tests below are in `crates/qt-cli/tests/rpc.rs`.

| Command | Rust owner | Existing local test / coverage |
|---|---|---|
| prompt | session::prompt/start_prompt | prompt_streams_events_and_reports_state, including busy followUp |
| steer | session::queue | prompt_streams_events_and_reports_state, idle |
| follow_up | session::queue | same, idle |
| abort | session::handle_interrupt | abort_stops_a_running_prompt; idle queue clear |
| new_session | session::new_session | sessions_fork_clone_switch_export_compact_and_bash, parent header |
| get_state | session::state | prompt_streams_events_and_reports_state |
| set_model | session::set_model | models_and_thinking_levels, missing model |
| cycle_model | session::cycle_model | models_and_thinking_levels |
| get_available_models | session::handle | models_and_thinking_levels |
| set_thinking_level | session::set_thinking_level | models_and_thinking_levels, invalid level |
| cycle_thinking_level | session::cycle_thinking_level | models_and_thinking_levels |
| set_steering_mode | session::set_queue_mode | prompt_streams_events_and_reports_state |
| set_follow_up_mode | session::set_queue_mode | same |
| compact | session::compact | sessions_fork_clone_switch_export_compact_and_bash |
| set_auto_compaction | session::handle | prompt_streams_events_and_reports_state, persisted setting |
| set_auto_retry | session::handle | same; auto_retry_and_extension_hook_errors_are_streamed |
| abort_retry | session::handle_interrupt | prompt_streams_events_and_reports_state only calls idle |
| bash | session::bash | sessions_fork_clone_switch_export_compact_and_bash |
| abort_bash | session::handle_interrupt | same, running sleep cancellation |
| get_session_stats | session::handle | prompt_streams_events_and_reports_state |
| export_html | session::export_html | sessions_fork_clone_switch_export_compact_and_bash |
| switch_session | session::switch_session | same, missing file |
| fork | session::fork | same, invalid entry |
| clone | session::clone_session | same |
| get_fork_messages | session::handle | same |
| get_last_assistant_text | session::handle | prompt_streams_events_and_reports_state |
| set_session_name | session::set_session_name | sessions_fork_clone_switch_export_compact_and_bash, empty name |
| get_messages | session::handle | prompt_streams_events_and_reports_state |
| get_commands | session::commands | protocol_errors_commands_memory_and_subagents, project extension and prompt |
| memory | session::memory | protocol_errors_commands_memory_and_subagents, disabled and invalid; memory_scope test for configured runtime |
| subagent | session::subagent | protocol_errors_commands_memory_and_subagents, list and disabled |

## Events and bidirectional UI

| Wire type | Owner | Evidence / limitation |
|---|---|---|
| agent_start, agent_end, turn_start, turn_end | PiEventSerializer | core events_json serializer tests; live prompt RPC |
| message_start, message_update, message_end | PiEventSerializer | core serializer tests exercise text, thinking and tool-call deltas; live prompt RPC |
| tool_execution_start, tool_execution_update, tool_execution_end | PiEventSerializer | core serializer tests; live tool progress not asserted by basic RPC prompt |
| queue_update | serializer / session::emit_queue | prompt_streams_events_and_reports_state |
| compaction_start, compaction_end | PiEventSerializer | sessions_fork_clone_switch_export_compact_and_bash, manual success |
| auto_retry_start, auto_retry_end | PiEventSerializer | auto_retry_and_extension_hook_errors_are_streamed |
| extension_error | RPC extension integration | auto_retry_and_extension_hook_errors_are_streamed |
| extension_ui_request / extension_ui_response | rpc/ui.rs and protocol Frame::UiResponse | extension_dialogs_round_trip_over_rpc |
| session_info_changed | session::set_session_name | sessions_fork_clone_switch_export_compact_and_bash; Qt event |
| subagent_event | Qt integration | Qt extension to Pi protocol |

The server accepts command frames and UI response frames; event frames are
rejected. Malformed JSON, unknown types, duplicate IDs, CRLF and correlation
are covered by protocol_errors_commands_memory_and_subagents. Pi UI methods
have differing support in headless hosts, so a dialog round trip alone is
insufficient evidence for every notification/widget method.

## Remaining targeted checks

Run locally with no external provider:

```sh
cargo test -p qt-cli --test rpc
cargo test -p qt-core events_json
cargo test -p qt-cli --test memory_scope
```

The RPC integration harness starts a loopback mock provider and isolated
settings. Add focused cases for abort_retry during a backoff, compact
cancellation/failure, live steer and follow_up under both queue modes,
message images through the provider request, and extension UI cancellation
and late responses. Assert event ordering and correlated response envelopes.
Check model/thinking cycling with a single eligible model, clone with an
empty session, and persisted session restoration after compaction. These
edge cases cannot be inferred from command-name parity. Validate UI
notification/status/widget behavior against the intended headless contract
before claiming full extension UI parity.

## Active retry and queue verification

Executed against the local `target/redesign/qt-cli` binary with an isolated
home, temporary project, no tools and a loopback OpenAI-compatible provider:

```sh
python3 sdk/check-rpc-queue.py target/redesign/qt-cli
```

The fixture returned one HTTP 503 and observed `auto_retry_start`; sending
`abort_retry` interrupted the configured 10-second backoff in under five
seconds, produced unsuccessful `auto_retry_end` and `agent_end`, and made
only one provider POST. With the first POST held open, two steers and two
follow-ups were queued. The state reported four pending messages. With
`one-at-a-time`, five POSTs delivered hold, steer A, steer B, follow A,
follow B in order. With `all`, three POSTs delivered hold, both steers,
then both follow-ups. The script checks each request's user-message sequence.
This exercises the successful queue path and active cancellation with the
local binary; it does not establish behavior for concurrent clients or
external providers.

## Additional offline RPC checks

Linux CLI 9aa23156, disposable agent homes and loopback providers only.

- `sdk/check-rpc-images.py` observed one PNG data URI in a single provider request. Cancelling confirmation returned false. A duplicate reply was rejected. After the input timed out, the late reply had no effect and get_state succeeded.
- `sdk/check-rpc-edges.py` checked empty and single-model cycling, an empty clone failure and a session too small to compact. A summary HTTP 400 produced a failed response and a non-aborted end. Cancellation during a held summary produced an aborted end. Both left messages unchanged. A successful retry persisted the compaction in JSONL. A fresh process reopened the same session ID and path with identical messages.

These runs exercise the protocol with simulated model responses and local storage. They do not exercise real provider accounts.
