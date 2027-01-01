# Desktop host audit

Register IDs below refer to implementation-register.jsonl. Pending remains appropriate where the record combines automated and manual/platform gates. Paths are relative to crates/qt-app/src unless specified. The P5 RC workspace test log is target/p5-rc/rc-test.log; it ends successfully. It does not establish platform, live-service or interactive coverage.

## Framework

| ID | Owners and evidence | Remaining qualification |
|---|---|---|
| fad2a04cc613 | main.rs, startup.rs, desktop.rs; qt-runtime and qt-cli tests in RC log | Check release binaries and platform startup/headless packaging. |
| 7b277c19ca96 | layouts.rs (combined_workspace_preserves_splits_and_does_not_mutate_write), desktop/project.rs, files.rs, files/recovery.rs (checkpoint_before_save_cannot_resurrect_superseded_text_after_exit); PLAN Bevy verification | UI checks recorded for isolated Linux; no platform sign-off. |
| e6dc5c077273 | qt-core/src/decisions.rs, decisions/authority.rs; chat review UI, desktop/activity.rs, files/changes.rs; sdk/check-tool-review.py and PLAN P3 recovery evidence | Passed the two-project recovery run below. |
| 99e720156fc3 | desktop.rs load_project/navigate/poll, write_workspace; desktop/project.rs Workspace::load; qt-core/src/engine.rs update_settings/reload_settings; engine project_settings_writes_preserve_sibling_changes_and_invalid_files | Follow-up audit and isolated held-lock and cross-project checks passed below. |
| 689bbfdfc529 | desktop.rs load_project, layouts.rs, files/recovery.rs; PLAN Bevy verification | Linux Xvfb startup, switch, editing and redocking observed; other platforms remain separate. |

## Desktop port status

| ID | Owners / checks | Evidence or outstanding gate |
|---|---|---|
| 3733c973390d | chat/transcript.rs, chat/transcript/compaction.rs, chat/transcript/media.rs; parallel_replies_reused_ids_and_orphans_stay_on_their_own_turn | PLAN P1b and sdk/check-transcript-media.py; width/scale and accessibility evidence in PLAN. |
| a1b620e9eb6a | desktop.rs header, chat/preferences.rs, chat/preferences/picker.rs, services/panels.rs, desktop/usage.rs | Cross-cutting audit, see docs/desktop-parity-audit.md; do not infer release sign-off from unit results. |
| 456957801fa6 | chat/transcript.rs tool and diff_lines; files/changes.rs | PLAN transcript live/reopened checks; linked cards and diff regression tests in RC. |
| b088d028e221 | chat/transcript/compaction.rs, chat/transcript/media.rs, chat/transcript.rs; sdk/check-transcript-media.py | PLAN P3 records latest/older, fork, images and reopened session; owner64 measured streaming scroll geometry and provider context with sdk/check-thinking-live.py --boundary. Owner67 checked the divergent branch and forked JSONL with sdk/check-transcript-history.py. Platform qualification remains separate. |
| 037b0c7b4618 | desktop/usage.rs delayed_balance_is_discarded_on_account_and_project_switch; desktop/indicators.rs | PLAN P3 account discovery and credit refresh loopback; real provider sign-in unverified. |
| d1a3062c0d5e | chat/preferences/picker.rs routes_keep_namespaces_and_ambiguous_local_names; chat.rs model_button | Shared picker and scope tests; PLAN model fixture desktop evidence. |
| 4112ca6557c3 | files.rs, files/library.rs, files/writer.rs, layouts.rs; PLAN P2a | Existing-draft isolation and restore recorded on Linux. |
| 6d5c948900c7 | qt-novel/src/book.rs, workshop.rs, reader.rs; files/ledger.rs, files/writer.rs, desktop/project.rs | PLAN P2 advanced workflow evidence; preserve limits noted there. |
| 291ebd52dff3 | projects.rs save/remote_browser, projects/picker.rs, qt-core/src/ssh.rs | Owner150 verified guest-only folder browsing, wrong key, cancel, reconnect, remote switch, return and offline protection in a separate Linux VM. |
| cc97ce6d7da9 | chat/preferences.rs, chat/preferences/general.rs, services/ollama.rs, qt-core/src/auth/mod.rs | PLAN P4 settings and account loopback checks; live OAuth/revocation and failures remain open. |
| d7233d2968ab | desktop/thread_ops.rs, desktop/activity.rs, services/extension_ui.rs, services/extension_keys.rs, chat/input.rs | Bevy b3cc2a96 verified custom message and dialog callbacks plus unopened-project Peek and exact Jump after restart. The command-results fixture isolated overlapping replies and protected the second draft. On c2bb6229, check-model-refresh.py verified explicit Enter, both provider outcomes and unchanged selection. Busy Memory kept the earlier result and waited for explicit retry. See PLAN.md for theme, long output and copy checks. |
| 9aececd9fe9f | services/memory.rs, services/panels.rs, services/llama.rs, services/subagents.rs; qt-subagents/tests/workers.rs | PLAN P4 fixture evidence; connected services/disconnection remain. |
| 6db94118d9fd | phase_trace.rs, viewport/, packaging/scripts/ | PLAN P5 RC tests and measured runs; qualify release revision and platform installers independently. |

## Follow-up on the Linux desktop

- `sdk/check-review-projects.py` with b7cca836 deferred A while B opened, refused an externally changed file in B, rejected the deferred A request and restarted with a fresh A review pending. The interrupted run retained its project identity. Six loopback requests, no replay or unintended writes. See `target/review-project-gate-final2`.
- ProjectStore work now runs on blocking workers. The local add/edit/remove probe and `sdk/check-ssh-projects.py` on 5ad65e1d exercised rejected login, cancellation, reconnect, browsing and switching to the loopback SSH project and back. Real remote credentials were not exercised.
- The desktop reload fixture on 8a9cbd56 replaced a running indicator extension between turns and observed the revised message and default thinking placeholder. A later [concurrent reload](#concurrent-reload-during-streaming) exercised the session presenters while both threads were active.

## Drawing-thread and switching risks

- desktop.rs::load_project canonicalizes, verifies identity, builds runtime and loads Workspace on a dedicated thread. navigate guards a replaced project and session before committing. poll installs the result. navigate explicitly rejects navigation while loading or detail work is active, so the single loading slot is guarded for navigation. Verify other callers of load do not bypass the guard during startup recovery or thread actions.
- desktop.rs::write_workspace serializes theme/layout/draft and settings refresh writes away from draw. The refresh loop in poll compares cached revisions. qt-core/src/engine.rs::update_settings takes a blocking filesystem lock, reads and saves, then reloads policy. The general preferences path uses spawn_blocking; chat.rs::model_button uses chat/actions.rs::task. Check lock contention for any other callers before treating all settings changes as nonblocking.
- Before the follow-up, projects.rs::load/save used engine.spawn but synchronous ProjectStore catalog/configure operations run inside async tasks. They can occupy Tokio workers; SSH save also performs synchronous store work after network await. Separate blocking work if measured contention warrants it.
- desktop/project.rs::Workspace::load reads project settings, sessions, layouts and package data on the project loader. Its Workspace::poll and desktop.rs::poll run on the UI thread. Keep future filesystem or command calls out of these paths.
- desktop/indicators.rs runs git via Command::output inside runtime_handle().spawn_blocking in Indicators::poll; the draw path polls the channel. desktop/atlas/storage.rs and desktop/trail.rs take file locks; verify callers dispatch persistence to the writer. projects/picker.rs runs native dialog commands and requires worker dispatch.
- For review qualification exercise two open projects, reject one pending request, defer another, modify a reviewed file externally, then restart with pending work. Verify no mutation replay, project identity, and persisted outcomes. Unit tests and the existing isolated single-project undo/restart checks cover pieces of this contract.

### Concrete synchronous settings issue

`services/memory.rs::settings` handles “Save validated settings” directly in the egui draw callback and calls `Engine::update_settings`. That acquires the blocking settings.json lock, reads and writes the file and reloads policy. A competing writer can freeze drawing. Use the existing Memory task/result mechanism or the workspace writer for this operation, preserving validation and reporting errors. In contrast, general preferences, model scope and Ollama persistence use blocking workers, and git indicators use spawn_blocking. Chat approval/rejection uses `chat/actions.rs::task` on a worker and waits on the runtime there. Verify the Memory save with a second process holding the settings lock before closing the drawing-thread audit.

Memory settings fix: the validated JSON snapshot is saved on a blocking worker, with the existing busy state and a dedicated result delivered through the Memory response channel. Errors leave the editor text intact. Isolated Linux Xvfb `sdk/check-memory-desktop.py` passed on binary SHA-256 7df999e12716603554505e10129f7d231fc15daeda4d62200c71107e3168d2e0. It toggled Automatic recall, saved, checked settings.json and reopened Settings after restart. Captures are in `target/host-memory-check`. The follow-up contention/failure check is recorded below.

The Linux `sdk/check-memory-desktop.py --settings-only` follow-up used a private copy of the same binary. With settings.json.lock held via flock, the save remained pending and the layout menu opened. The test replaced settings.json with malformed JSON before releasing the lock. The UI displayed the parse error and retained the unchecked Automatic recall setting. Restoring the original JSON and retrying saved automaticRecall=false; the malformed file was not overwritten. Evidence is in `target/host-memory-lock11` including the waiting menu, failure and saved/restarted views. The error assertion uses OCR and the persisted value is checked directly.

### Host audit follow-up

The two-project Xvfb run in `target/p5-rc/owner27-decisions-fixed/summary.json` used binary ab00e7c06f9f. The first project deferred then rejected the review. A conflicting external edit survived the second project's attempted approval. Restart with another pending request did not replay it. Six loopback calls in total.

Reviewed global and project settings updates, thinking, model and scope persistence, reload, memory, project store, folder picker, Git indicators, Atlas and Trail. Settings writes use blocking workers, chat tasks or service jobs. Project catalog and SSH configuration persistence moved off the async worker. The native picker and git polling dispatch to workers and Atlas and Trail use the writer. The local model service schedules UseModel through its service task. Synchronous work inside a runtime task can still occupy that worker. This audit covers the drawing thread and does not measure every service's latency.

On Linux, `target/p5-rc/owner39-preferences2` recorded one settings write after two clicks during lock contention. The last model stayed enabled, malformed and externally changed files survived, and the next local request carried high reasoning effort. `target/resource-refresh-owner41c` confirmed a switch from Skills to Prompts and two changes to the same prompt before reload. The list showed the configured value separately from the still-loaded resource. The owner41 workspace run passed formatting, strict Clippy and tests (1,465 passed, 26 ignored).

## Bevy desktop follow-up

On private Linux Xvfb, sdk/check-redock-project.py on owner53 saved a Markdown
edit, dragged Companion into the editor group and resized the separator. The
saved leaf contained both Assistant and Editor. The reopened screenshot shows the
two tabs in the same group. A separate project retained its own layout when the
first was reset. Both files matched the expected bytes after restart. See
target/p5-rc/owner53-redock6. sdk/check-document-pin.py on the same build
verified pin, unpin, restart and no-session isolation in owner53-pin-scope.
sdk/check-writing-presets.py on owner54 measured all six writing arrangements at
1320×880 and 2640×1760 on plain Markdown. The domain views had no linked data
in that run. See owner54-writing-presets and owner54-writing-presets-2x.

The host entry points in main.rs, startup.rs and desktop.rs use the Bevy stack.
The Linux release smoke exercised CLI help, print, RPC, server and export. See
target/p5-rc/linux-smoke. The Windows smoke covers the earlier MSVC snapshot.
Neither it nor Linux Xvfb provides interactive Windows or macOS sign-off.

### Separate SSH host in a disposable VM

Run from the repository root as an unprivileged Linux user. The guest requires a
readable x86_64 kernel with built-in virtio networking, devtmpfs and initramfs
support. The fixture uses QEMU, static BusyBox, split OpenSSH server binaries,
OpenSSL, cpio and gzip. The UI driver uses Xvfb and the normal private-display
test dependencies. Use a trusted distribution kernel. The qualification used
the package-manager-verified Ubuntu 7.0.0-56-generic image, extracted locally
without installing it.

```sh
python3 sdk/check-ssh-projects.py "$QT" "$OUT/guest" --guest-kernel "$KERNEL"
python3 sdk/check-ssh-projects.py "$QT" "$OUT/disconnected" --guest-kernel "$KERNEL" --offline
```

The desktop connects to a loopback port forwarded to the VM. The guest owns its
own kernel, OpenSSH server and project tree. Only a newly generated test host
key, the test client's public key and the fixture server configuration are
copied into its filesystem alongside the guest programs. No host project
mounts or outbound guest connections are required. Before starting QT the
driver verifies the pinned host key, a distinct boot ID and a remote folder
which is absent on the host. The ordinary loopback gate remains available
without a kernel argument.

## Concurrent reload during streaming

On a private Linux display, `sdk/check-extension-reload.py` held the old
Rhai message-update callback inside a local child process in thread A.
Thread B reloaded the project runtime, started a reply using the replacement
extension and received an unsent draft. The test released A while B was
still streaming. The old handler attempted to replace progress and editor
text. B retained the replacement status and copied back the exact draft.
Back showed A's original request and reply. Returning to B and submitting
the draft invoked the replacement again. The [receipt](workspace-examples/working-latency/reload.json)
identifies the extracted Linux executable. The fixture checked all three
loopback request histories. The runtime suite separately exercised replacement
while an extension dialog was open.

Run `env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-extension-reload.py "$binary" "$output"`.
The desktop test uses a held host call so the second thread remains accessible.
It establishes visible session isolation for this sequence. It does not
exercise an interactive modal dialog on another platform.

## Account draft isolation

Compare the [original field after switching](workspace-examples/account-drafts/before.png) with the [cleared field on the updated desktop](workspace-examples/account-drafts/after.png). The isolated Linux test used two disposable keys and a private agent directory. On build `23c3b062`, typing a replacement for Anthropic, switching to OpenAI and pressing Save wrote the Anthropic draft into the OpenAI entry. On `39020608`, switching providers cleared the field and disabled Save. Returning to the original provider, closing and reopening Preferences, and hiding Settings behind Companion all discarded unsaved input. Undo could not bring a discarded or submitted key back. Empty saves preserved the exact file. An explicit replacement changed only the selected provider. Run `sdk/check-account-key-drafts.py` with the desktop binary and an empty output directory.

The desktop discards password-field undo history for both API keys and pasted authorization codes. Changing provider while an explicit save is in progress cannot redirect that save. Its result names the provider. Closing Preferences cancels the pending sign-in, and logout cancels a matching sign-in.

The previous two-project test clicked an outdated breadcrumb position and stayed in the first project. The corrected run of `sdk/check-account-discovery.py` showed project-first at $42.75 and project-second at $82.75 after replacing the fake OpenRouter key. Returning to project-first showed $82.75 with Companion closed, then unavailable after sign-out. Discovery, offline reuse and three sign-in cancellations passed. These are local provider fixtures. Live provider login and service-side revocation remain open.

### Failed and delayed provider replies

The loopback tests use disposable homes, local HTTP servers and synthetic credentials. Before the fix, an error included the fixture's private marker. In a separate test, a successful token reply overwrote the replacement key entered while sign-in was pending.

- `auth::cancel_test::failed_token_requests_keep_response_secrets_out_of_errors_and_storage` exercises login and refresh for Anthropic and OpenAI Codex. Each receives an HTTP 401, malformed JSON, an incomplete token, a blank refresh token, an overflowing expiry and a zero expiry. The fixture observes 24 requests. The resulting errors identify the provider and operation, retain HTTP 401 for the rejected requests and omit the marker from both the URL and response. The stored key stays byte-identical.
- `auth::cancel_test::pending_login_respects_concurrent_credential_changes` edits the credential store while the browser flow is pending. A same-provider replacement or logout wins over the late token. A change to another provider survives alongside the successful sign-in. The store is locked only for the final comparison and write. This compares the credential at the start and end of the operation. It does not detect intervening changes that restore an identical record.
- `auth::cancel_test::cancel_during_token_exchange_preserves_existing_key` holds a real token POST open. Cancellation returns without a server response. The write path also checks cancellation after taking the store lock.

The final Linux research build `44f07641` passed both desktop checks again with isolated agent homes. The credit checks asserted the active project name at each balance observation. To repeat on an isolated display, set `binary` to the QT executable and `output` to a new directory, then run

```sh
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-account-key-drafts.py "$binary" "$output/keys"
env -u DISPLAY -u WAYLAND_DISPLAY python3 sdk/check-account-discovery.py "$binary" "$output/discovery"
```

### Restoring an interrupted review from another project

Owner484 used Linux desktop `03b570e0adce` with disposable projects and a loopback provider. Run `sdk/check-review-projects.py QT OUT` under an unset DISPLAY and WAYLAND_DISPLAY, then repeat with fresh output directories and each of `--rollback` and `--unopened`.

- Deferring and rejecting in the first project left the external change in the second intact. Restart displayed the interrupted review without replay. The provider saw six calls.
- In the partial rollback case, A stayed saved, B was restored, C remained blocked and recovery was visible.
- After restart with only A open, inspecting B kept A active. Jump opened B's original conversation and showed “Edit B” and “Review requested · edit B.rs”. The Review tab showed “Diff and tests” with no Approve action. No file changed and the provider count stayed at two.

The first full-window OCR omitted the visible target after “Review requested”. The harness now reads the entire Companion at three times its native resolution and confirms the Review tab content before checking for an absent approval. The [recorded checks](workspace-examples/native-formatting/verification.json) also include the model picker refresh check on this executable. They cover local recovery and catalog behavior. Live account and installed-platform qualification remain separate.
