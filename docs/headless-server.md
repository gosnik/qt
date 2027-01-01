# Headless server (`qt-cli serve`)

`qt-cli serve` runs qt without a window as a web server. `qt serve` and `qt --headless`
do the same from the desktop binary without opening a window. It covers both services of
Plex's `~/ai-stack`:

| ai-stack | qt |
| --- | --- |
| `inference/gateway.py` on port 8080: `/v1/*` for llama.cpp, Strata, FLUX and speech workers, one GPU owner at a time | The **model gateway**: `localModels.workers` supervised by qt, the same routing and exclusive switching |
| `ai-stack serve` (FastAPI) on port 4000: `/run`, `/stream`, `/sessions`, `/usage`, `/v1/*` proxy | The **agent API**: the same endpoints and response shapes, with each task run as a qt agent turn |
| LangGraph classifier, retrieval, compressor, Hermes worker, verifier | qt's agent loop with tools: project index, `read`/`grep`/`bash`, subagents, compaction. The optional classifier picks a model per task |

## Endpoints

| Method and path | Meaning |
| --- | --- |
| `GET /health` (`/api/health`) | `{"status":"ok","backend":<worker owning the GPU>,"busy":bool,"workers":[...],"agent":bool}`. Never needs a key |
| `GET /v1/models` | Every worker model: `id`, `object`, `owned_by: "local"`, `architecture.input_modalities` / `output_modalities`, `context_length`, `worker` |
| any other path, such as `/v1/chat/completions`, `/v1/responses`, `/v1/messages`, `/v1/images/generations`, `/v1/images/edits`, `/v1/audio/speech` or `/sdapi/v1/txt2img` | Routed by the JSON `model` field, else by the path, to the owning worker. Streams through unbuffered |
| `POST /run` `{"task", "goal"?, "session_id"?, "model"?}` | Runs the task and returns `{"status":"success","final_response","session_id","route","model","hermes_brief":null,"verification_results":null}`. A failure returns HTTP 500 with `{"detail"}` |
| `POST /stream` (same body) | SSE `data:` events. `status` (`classify`, `classified` with `route`/`files`, `generate`, `retry`, `compact`), `token`, `thinking`, `tool` (`phase` `start` or `end`), `usage`, and finally `done` (`route`, `session_id`) or `error`. Closing the connection aborts the run |
| `POST /sessions` | `{"session_id"}`, a new persistent Pi session in the server's session directory |
| `GET /sessions` | `{"sessions":[{"id","created_at","updated_at","entry_count","title"}]}`, newest first |
| `GET /sessions/{id}` | `{"id","created_at","updated_at","entry_count","entries":[{"task","route","model","timestamp"}],"name","model"}` |
| `GET /usage`, `DELETE /usage` | Token and cost totals per `provider/model` for agent runs since start (ai-stack's `usage_tracker.totals()` shape) |

Tasks run one at a time in the server's working directory (`--cwd`, else the current
directory), with the tools, extensions, MCP servers, memory and subagents of an ordinary
qt session. A task with a `session_id` continues that session's conversation. Other tasks
run in a fresh, unsaved conversation, so ai-stack's last-five-turns history block is not
needed. Set `model` to `provider/id` or a local model id to skip routing.

For authenticated media uploads, background jobs, and the desktop Model jobs
window, see [Media inputs and model jobs](model-gateway-media.md).

## Security

The agent API can run shell commands on the server host. qt therefore listens on
`127.0.0.1` by default and refuses a non-loopback `--host` unless an API key is configured
(`QT_SERVER_API_KEY`, `server.apiKey` or `--server-api-key`) or `--allow-unauthenticated`
is passed. Clients send the key as `Authorization: Bearer <key>` or `X-Api-Key: <key>`.
Only `/health` is exempt. When a key is set, the key is not forwarded to workers.

ai-stack's ports 4000 and 8080 had no authentication. Its README says `api.qtbits.com`
proxies to port 4000, but Plex's Caddy actually sends that host to `127.0.0.1:8000`, so
the API is reachable on the LAN and over Tailscale only. LAN clients now need the key. The
desktop app's `ollama.instances[]` entry for Plex takes it as `apiKey`. The ai-stack Node
CLI sends no key.

## Settings

### `localModels.workers[]`

| Key | Meaning |
| --- | --- |
| `id` | Worker name (no `/` or spaces) |
| `kind` | `strata`, `llama-server`, `process`, `systemd` or `attach` (default). An attached worker is already running, so qt never starts or stops it |
| `baseUrl` / `host`, `port` | Server origin (a trailing `/v1` is ignored). Defaults: `127.0.0.1`, Strata port 18085, llama-server port 8081 |
| `models[]` | A string id, or `{ "id", "name", "upstream", "input", "output", "contextWindow", "maxTokens", "reasoning", "default", "requestDefaults", "aliases" }`. `upstream` renames the model sent to the worker, and `null` removes the field. `input` and `output` default to `["text"]`. `requestDefaults` are added when absent |
| `paths[]` | Path prefixes the worker owns. A prefix ending in `/` matches anything below it. Workers without `paths` serve the text APIs that no other worker claims |
| `exclusive` (default `true`), `group` (default `gpu`) | Managed workers in an exclusive group run one at a time. QT reserves the group through the end of the response, including streams |
| `readyPath` (default `/v1/models`), `readyTimeoutSecs` (600), `stopTimeoutSecs` (70), `requestTimeoutSecs` (3600) | Readiness polling, graceful stop (SIGINT to the process group, then SIGKILL) and the timeout for qt's own requests |
| `env`, `cwd`, `log` | Environment, working directory and log file of a spawned process. The log defaults to `~/.qt/local-models/<id>.log` |
| `apiKey`, `compat` | Bearer key for the worker; chat-completions compat overrides for qt's own requests |
| `enabled: false` | Skip the worker |

The kinds:

- `strata`: `profile`, `binary` (default `~/.local/bin/strata`, else `strata` on `PATH`),
  `parallel` (1), `offline` (true), `shutdownTimeoutSecs` (15), extra `args`. qt runs
  `strata serve --profile <profile> --host <host> --port <port> --parallel <n> --offline
  --shutdown-timeout <s> [args]`, the invocation `ai-stack-strata.service` uses. Strata
  models default to `reasoning: true`.
- `llama-server`: `binary` (default `llama-server`) and `args`. qt appends `--host` and
  `--port` unless they are already in `args`.
- `process`: `command` (argv array) plus `args`. Needs `baseUrl` or `port`.
- `systemd`: `unit`, `user` (default `true`). Uses `systemctl [--user] start|stop`. A
  failed or inactive unit fails readiness at once.

Before spawning a process, QT checks literal loopback addresses and
`localhost` for an existing listener. If the port is occupied, the gateway
returns HTTP 503 without sending an HTTP request to that listener. Stop
the other server and retry, or use `attach` for a server you manage yourself.
A successful HTTP response must also come while the managed child is alive.
The port check cannot identify the listener if another program takes the
port during startup. Host aliases and non-loopback addresses skip this
check. Run process workers on dedicated local ports.

On Unix QT restores the default SIGINT behavior in a newly launched process,
even when the shell started QT in the background with SIGINT ignored.
Workers can still install their own shutdown handlers.

Use a separate group for externally managed endpoints. An all-`attach` group
serializes QT requests, but its servers keep running. QT refuses to switch
between managed workers and attached endpoints within one group because
it cannot stop an external server. Give independent CPU services their
own group or use `exclusive: false`.

When configuration changes, existing requests keep their leases. A removed
managed owner is stopped before another worker takes its group, or on
shutdown. Changing an ungrouped worker waits for that worker’s responses
to finish. Unchanged ungrouped requests can run concurrently. A request
that waited for an outdated definition must be retried. If moving a worker
ID to another group while it is running, stop the old owner first or
restart the supervisor. A failed stop prevents replacement.

To verify streaming locally, run
`python3 sdk/check-local-stream-lease.py target/debug/qt-cli`.
This uses a temporary home and two loopback servers. It checks both
end-of-stream and client disconnect.

Text-output models (and image-only models) also appear in the desktop app, `qt-cli` and
subagents as the `local` provider (`local/<id>`). They take the same exclusive lease, so a
conversation and gateway traffic never fight over the GPU. Speech-only models are
available only through the gateway.

### `server`

| Key | Meaning |
| --- | --- |
| `host`, `port` | Listen address (default `127.0.0.1:4000`) |
| `apiKey`, `apiKeyEnv` (default `QT_SERVER_API_KEY`), `allowUnauthenticated` | Authentication |
| `upstreamUrl` | Proxy for requests no worker serves, for example the old gateway during a staged migration |
| `cors` | Send `Access-Control-Allow-Origin: *`, as the ai-stack gateway did |
| `maxBodyMb` (128), `gateway` (true) | Request size limit; turn the gateway off |
| `agent.enabled`, `agent.model` | Turn the agent API off; set the default task model |
| `agent.classifierModel`, `agent.routes` | Optional routing. The classifier gets ai-stack's `classify` prompt and picks `local_only`, `cheap_cloud`, `strong_cloud` or `reasoning_cloud`. An unusable answer falls back to `local_only` |
| `agent.redactCloud` (true) | Apply ai-stack’s secret patterns to outgoing cloud text, including tool results and session replay |

In server mode, `--api-key` and `--server-api-key` both require authentication
from clients. Supply only one. For an upstream provider in server mode use
`--provider-api-key` with `--model`. Ordinary CLI prompts still use `--api-key`
for the upstream provider. Prefer `QT_SERVER_API_KEY` to avoid exposing a server
key in process listings.

Flags override settings: `--host`, `--port`, `--server-api-key`, `--allow-unauthenticated`,
`--upstream`, `--cors`, `--no-agent`, `--no-gateway`, `--agent-model`, `--cwd`, and every
`qt-cli` runtime flag (`--model`, `--tools`, `--no-extensions`, `--offline`, ...).

## Replacing ai-stack on Plex

This `~/.qt/settings.json` reproduces the gateway's models and the workflow's routes.
Strata and llama.cpp are run by qt. FLUX and speech keep their existing user units.

```json
{
  "localModels": {
    "workers": [
      {
        "id": "text", "kind": "llama-server",
        "binary": "/home/adam/ai-stack/inference/build/bin/llama-server",
        "args": ["--models-preset", "/home/adam/ai-stack/inference/models.ini", "--models-max", "1"],
        "port": 18081, "cwd": "/home/adam/ai-stack/inference",
        "env": { "HIP_VISIBLE_DEVICES": "0", "ROCR_VISIBLE_DEVICES": "0" },
        "models": [
          { "id": "qwen4", "default": true, "input": ["text", "image"], "reasoning": true },
          { "id": "qwen4-abliterated", "input": ["text", "image"], "reasoning": true }
        ]
      },
      {
        "id": "strata", "kind": "strata",
        "profile": "/home/adam/ai-stack/inference/strata-profile.json",
        "port": 18085, "cwd": "/home/adam/ai-stack/inference", "stopTimeoutSecs": 30,
        "env": { "HIP_VISIBLE_DEVICES": "0", "ROCR_VISIBLE_DEVICES": "0" },
        "models": [
          { "id": "qwen4-strata-experimental", "upstream": "qwen4-35b-a3b-gsq-rco-iq3_s" }
        ]
      },
      {
        "id": "image", "kind": "systemd", "unit": "qwen4-flux.service", "port": 18082,
        "paths": ["/v1/images/", "/sdapi/"],
        "models": [
          { "id": "flux3-klein", "upstream": null, "input": ["text", "image"], "output": ["image"],
            "requestDefaults": { "size": "1024x1024" } }
        ]
      },
      {
        "id": "speech", "kind": "systemd", "unit": "ai-stack-tts.service", "port": 18083,
        "paths": ["/v1/audio/speech"],
        "models": [
          { "id": "qwen3-tts-1.7b", "output": ["audio"],
            "aliases": ["Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice"] }
        ]
      },
      {
        "id": "voxcpm", "kind": "systemd", "unit": "ai-stack-voxcpm.service", "port": 18084,
        "paths": ["/v1/audio/speech"],
        "models": [ { "id": "voxcpm2", "output": ["audio"], "aliases": ["openbmb/VoxCPM2"] } ]
      }
    ]
  },
  "server": {
    "host": "0.0.0.0", "port": 4000,
    "agent": {
      "model": "local/qwen4",
      "classifierModel": "local/qwen4",
      "routes": {
        "local_only": "local/qwen4",
        "cheap_cloud": "openrouter/deepseek/deepseek-chat",
        "strong_cloud": "openrouter/anthropic/claude-sonnet-4.5",
        "reasoning_cloud": "openrouter/openai/o3-mini-high"
      }
    }
  }
}
```

Leave out `classifierModel` to run every task on `agent.model`, which skips the extra
classification request. Cloud routes need `OPENROUTER_API_KEY`, or a key stored with
`/login` in qt.

Plex's deployed config (2026-12-19) also serves the other standalone models in
`~/ai-stack/models/`: `models.ini` presets and `text` worker entries for
`huihui-qwen3.8-27b-abliterated`, `qwopus3.5-9b-q6-k`, `qwopus3.5-9b-q8-0`,
`bonsai-8b-q1-0`, `qwen3-8b`, `flux2-klein-text-encoder`,
`qwen3-vl-8b-instruct-uncensored` and `qwen3-vl-4b-instruct-uncensored`, plus process
workers in the `gpu` group for `flux2-klein`, `pornworks-sdxl` and `pornworks-pony`
on ports 18086–18088 using the HIP `sd-server`. `qwen2.5-coder-14b` is left out because
its GGUF is truncated; Qwen-Image-2.1 image generation is not served because only its
Qwen3-VL-8B text encoder and a LoRA are present, with no diffusion model or VAE.

Strata stays opt-in, like `qwen4-strata-experimental` on the old gateway. Engine 0.1.84
failed on the second consecutive ~13K-token prompt on this host, so keep `qwen4` as the
default.

Cut-over (done on Plex on 2026-12-19):

1. Build `qt-cli` on Plex (`cargo build --release -p qt-cli`; llama.cpp is not needed for
   the server) and install it as `~/.local/bin/qt-cli`.
2. Write `~/.qt/settings.json` as above, and put `QT_SERVER_API_KEY` and
   `OPENROUTER_API_KEY` in `~/.config/qt/server.env` (mode 600).
3. Stop and disable the old gateway and API, so that only qt owns the GPU:
   `systemctl --user disable --now qwen4` and `sudo systemctl disable --now ai-stack`.
   The FLUX and speech units stay installed; qt starts and stops them.
4. Install `packaging/linux/qt-server.service` in `~/.config/systemd/user/` with
   `WorkingDirectory=%h/ai-stack` (the agent's workspace), then start it:

```bash
systemctl --user daemon-reload && systemctl --user enable --now qt-server
```

To roll back, run `systemctl --user disable --now qt-server`, then
`systemctl --user enable --now qwen4` and `sudo systemctl enable --now ai-stack`. Unit
files and their earlier states are saved in
`~/ai-stack-migration-backups/20261219-qt-cutover/`.

## Differences from ai-stack

- Retrieval, compression, the Hermes worker and the verifier are replaced by the qt agent
  loop: the model reads files through the index and file tools, runs tests with `bash`, and
  qt compacts long contexts automatically. `hermes_brief` and `verification_results` are
  always `null`.
- With `agent.redactCloud` enabled, the server filters a copy of outbound system,
  user, assistant and tool text, including text from files, replay, classification and
  compaction. It also filters strings inside tool arguments and omits local tool
  diagnostics. The original tool result and local session remain on disk. Keyless
  remote HTTP endpoints also receive filtered requests. Keyless loopback models and
  the in-process llama backend stay local.
- The filter matches key-like assignments and long `sk-` tokens. Other sensitive
  content, images, signed reasoning, tool definitions, local logs and direct gateway
  traffic are outside this filter. Use a local model for confidential material.
- `/usage` counts agent runs only, not traffic proxied through `/v1/*`.
- The gateway serializes requests per exclusive group rather than globally, so a worker
  with `exclusive: false` (for example a CPU embedding server) serves alongside the GPU.
- A client that disconnects mid-stream closes the worker connection at once. Strata and
  llama.cpp stop generating when that happens. The old gateway read the response to the end
  first.
