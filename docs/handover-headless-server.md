# Handover: headless server, local model workers and the Plex cut-over (2026-12-19)

Read `AGENTS.md`, then the "Headless server and local model gateway" section of
`PLAN.md`, then `docs/headless-server.md` (user-facing reference). This note covers what
those leave out: where the code is, what is live, and what is still open.

## State in one paragraph

qt now supervises local inference servers (`settings.localModels.workers`) with exclusive
GPU switching, and exposes them as the `local` provider. It also has a headless web server,
`qt-cli serve` (also `qt serve` and `qt --headless`), which replaces Plex's `~/ai-stack`. On
Plex it is **deployed and live**: `qt-server.service` (systemd user unit) serves port 4000.
The old `ai-stack.service` (system) and `qwen4.service` (user gateway on 8080) are disabled.
**Nothing is committed**: the work sits uncommitted alongside a large amount of the user's
own uncommitted work (SSH projects, Windows packaging, ...). Do not commit, reset or stash
without asking.

## Code map

| Path | What |
| --- | --- |
| `crates/qt-core/src/local_models/config.rs` | Parses `localModels.workers`. Worker kinds: `strata`, `llama-server`, `process`, `systemd`, `attach`. Covers model upstream rename or strip (`upstream: null`), `requestDefaults`, aliases, path claims and `worker_for_path` / `worker_accepts` routing. Ties go to the first worker |
| `crates/qt-core/src/local_models/mod.rs` | `LocalModels` supervisor. `acquire(worker)` returns a `Lease`, which holds a tokio mutex for the exclusive group. Switching stops the group's other workers and starts this one (process group via `process_group(0)`, logs in `~/.qt/local-models/<id>.log`). It then polls `readyPath` and fails early when the process or unit exits. Stopping sends SIGINT to the group, then SIGKILL after `stopTimeoutSecs`. `shutdown()` stops everything, including systemd units in the config |
| `crates/qt-core/src/local_models/backend.rs` | `LocalModelsBackend` (`ProviderBackend`, id `local`). It streams through `provider::stream` with a cloned config, `backend: None`, the worker URL and the upstream id, and holds the lease for the whole response. Speech-only models are excluded |
| `crates/qt-runtime/src/runtime.rs` | Registers the backend after llama; adds `Runtime::local_models()`; workers stop in `Runtime::shutdown` |
| `crates/qt-server/src/lib.rs` | hyper http1 server, routing, auth (Bearer or `X-Api-Key`, constant-time compare; `/health` is open), CORS, SIGINT/SIGTERM shutdown, `run()` |
| `crates/qt-server/src/gateway.rs` | `/v1/models` and the proxy for every other path: route, rewrite the model field, lease, forward with streaming. Hop-by-hop headers are dropped, and so is the server's own key when one is set. `upstreamUrl` is the fallback |
| `crates/qt-server/src/agent.rs` | `/run`, `/stream` (SSE through an unbounded mpsc; a dropped client aborts the conversation), `/sessions`, `/usage`. Runs are serialized by `run_lock`. Sync engine calls go through `spawn_blocking`, because they may call `engine.block_on` internally |
| `crates/qt-server/src/routing.rs` | ai-stack classify prompt and parser, secret redaction, `resolve_model` (a local id, `provider/id`, or a known bare id) |
| `crates/qt-server/src/config.rs`, `cli.rs` | `settings.server` with flag overrides. `check_exposure` refuses a non-loopback bind without a key |
| `crates/qt-cli/src/main.rs`, `crates/qt-app/src/main.rs` | `serve` dispatch. The app dispatches before GPUI starts, so no display is needed |
| `crates/qt-server/tests/server.rs` | End-to-end test against a mock worker |
| `packaging/linux/qt-server.service`, `docs/headless-server.md` | Unit file and docs |

New dependencies: `hyper`, `hyper-util`, `http-body-util`, plus tokio's `net` and `signal`
features. Both `Cargo.toml` and `docs/dependencies.md` are updated.

Verification at handover: `cargo fmt --all --check`, `cargo clippy --workspace
--all-targets` (no warnings) and `cargo test --workspace` (56 test binaries) all pass.

## Plex deployment (live)

- Host `plex` (`~/.ssh/config`; LAN 192.168.2.254, Tailscale `plex.tail528242.ts.net`).
  Ubuntu 22.04, glibc 2.35, Radeon AI PRO R9700 (ROCm). **A binary built on the laptop
  will not run there (glibc 2.43)**, so build on Plex.
- Toolchain: rustup in `~/.cargo` (installed this session; minimal profile). Source copy in
  `~/qtbits/qt` (rsync from the laptop, excluding `target`, `.git`, `reference`, `models`,
  `third_party` and `archived`, so qt-llama builds without llama.cpp). Rebuild and
  redeploy:
  ```bash
  rsync -a --delete --exclude target --exclude .git --exclude reference --exclude models --exclude third_party --exclude archived --exclude slack-post ./ plex:qtbits/qt/
  ssh plex 'cd ~/qtbits/qt && ~/.cargo/bin/cargo build --release -p qt-cli && install -m 755 target/release/qt-cli ~/.local/bin/qt-cli && systemctl --user restart qt-server'
  ```
- Config: `~/.qt/settings.json` (mode 600) holds the workers `text` (llama-server spawned
  by qt, `models.ini`, port 18081), `strata` (`strata serve --profile
  ~/ai-stack/inference/strata-profile.json`, port 18085), `image` (`qwen4-flux.service`,
  18082), `speech` (`ai-stack-tts.service`, 18083) and `voxcpm`
  (`ai-stack-voxcpm.service`, 18084). The server listens on `0.0.0.0:4000`. The agent
  default and classifier are `local/qwen4`, with OpenRouter cloud routes.
- Model weights: all in `~/ai-stack/models/` (moved 2026-12-19; the table is in
  `~/ai-stack/inference/README.md`). That covers the Qwen4 IQ3_S folder, the abliterated
  GGUF, `strata-data/` (its symlinks are now relative), `flux3/`, the speech snapshots and
  `flux2-klein/`. `inference/` holds only code, builds and configuration (`models.ini`,
  `strata-profile*.json`). `tts_server.py` reads `../models/<repo>`. Backups of the edited
  text files are in `~/ai-stack-migration-backups/20261219-models-move/text-files.tgz`.
- Secrets: `~/.config/qt/server.env` (mode 600) holds `QT_SERVER_API_KEY` (generated) and
  `OPENROUTER_API_KEY` (copied from `~/ai-stack/.env`). Never print them. Read the key
  inside a remote shell: `K=$(grep ^QT_SERVER_API_KEY ~/.config/qt/server.env | cut -d= -f2)`.
- Unit: `~/.config/systemd/user/qt-server.service` (`WorkingDirectory=%h/ai-stack`, so the
  agent works in the ai-stack repo). Logs: `journalctl --user -u qt-server`; worker logs
  are in `~/.qt/local-models/`.
- Rollback: run `systemctl --user disable --now qt-server`, then `systemctl --user enable
  --now qwen4` and `sudo systemctl enable --now ai-stack`. The `sudo -n` call works for
  adam. The backup of the old units and their earlier states is
  `~/ai-stack-migration-backups/20261219-qt-cutover/`.
- **GPU contract:** only qt-server may start GPU workers. Do not start `strata`,
  `llama-server` or the FLUX/TTS units by hand while it runs. Send requests through port
  4000 instead.
- Verified live after the cut-over: `qwen4` chat (17 s cold), 401 without the key, `/stream`
  with the classifier and a `bash` tool call, sessions, `/run`, `/usage`, and one switching
  cycle: FLUX image (26 s), Qwen TTS WAV (54 s), Strata short prompt (123 s cold), back to
  `qwen4` (Strata stopped).

## Clients

- The laptop's `~/.qt/settings.json` `ollama.instances[id=plex]` now points at
  `http://192.168.2.254:4000` with `apiKey` (backup:
  `~/.qt/settings.json.bak-qt-cutover`). A `qt-cli --model openai-compatible:plex/qwen4`
  run works. Its first run after the change hung for 120 s, and three later runs were fast.
  The cause was not found; a one-off model rediscovery is suspected.
- Port 8080 is retired. No container or Caddy route used it. Caddy sends `api.qtbits.com`
  to `:8000`, not to 4000, despite what ai-stack's README says.
- The ai-stack Node CLI (`~/ai-stack/cli`) sends no API key, so it now gets 401.
  ai-stack's README and AGENTS.md on Plex still describe the old services.

## Open items (also in PLAN.md)

1. All seven models were re-verified through qt after the move (2026-12-19), including
   `qwen4-abliterated` and `voxcpm2`. Image generation from a *conversation*
   (`local/flux3-klein` through the provider backend) has not been exercised; the gateway
   path is verified.
2. Strata engine 0.1.84 crashes on the second consecutive ~13K-token prompt (see
   `~/ai-stack/inference/benchmarks/strata-comparison/README.md`). Keep it opt-in.
3. Redaction covers the task text only, not file contents tools read during cloud-routed
   runs. `/usage` ignores proxied `/v1` traffic.
4. An API-created session with no task exists only in memory until its first task, so it
   is lost on restart.
5. `local_models::shutdown()` stops every configured systemd unit, even when qt did not
   start it (this matches the old gateway).
6. A task waits behind any running task (global `run_lock`); there is no queue status or
   timeout.
7. Suggested follow-ups: add `AI_STACK_API_KEY` support to the Node CLI. Optionally add
   idle unload for workers (Strata's `--idle-unload` exists upstream). Commit the work
   once the user approves.
