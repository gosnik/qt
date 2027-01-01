# Providers and models audit

Scope is Milestone 4 in PLAN.md. IDs refer to implementation-register.jsonl.
The workspace log is target/redesign/bx-workspace-test.log. A passing unit
or mock test establishes the exercised contract only. Historical live claims
in PLAN are not fresh Bevy desktop qualification.

| Register ID | Current evidence and remaining checks |
| --- | --- |
| 46fc254b9ffd | provider/responses.rs covers replay and item IDs; openai_body_replays_reasoning_and_item_ids and process-stream tests pass in the workspace log. Live reasoning/cache/session headers need provider qualification. |
| e907d2675e27 | responses.rs codex_body_and_headers and codex_stream_against_mock_server pass. OAuth mock coverage exists; no live account used. |
| 2df9cb2fa666 | provider/codex_models.rs discovery, refresh and account scoping test passes. Startup and failure UI still need direct observation. |
| 51fc32ae32c6 | Catalog cache tests and OpenRouter discovery fallback pass. Verify scheduling and account-change behavior against final integrated build. |
| 3ddb27d5598b | responses.rs azure_endpoint_and_deployments passes; no Azure endpoint contacted. |
| 0c781f417245 | provider/openai.rs implements request compatibility; body_includes_tools_reasoning_and_tool_results and OpenRouter routing/cache tests pass. Review individual provider overrides when changing request shape. |
| 196100ad394c | DeepSeek recovery remains a provider parsing/retry concern. Workspace tests alone do not prove live provider behavior. |
| 74eee33ffed4 | anthropic.rs request, OAuth refresh, streaming retry and adaptive thinking tests pass. Live subscription not tested. |
| b38269f9dcb6 | Catalog/config and thinking logic remain in qt-core; local model and discovery tests pass. No live GGUF execution in the workspace log. |
| f7fdea5fdf8b | OpenRouter pricing, image detection, cache and credits mock tests pass. Desktop account balance requires separate account testing. |
| 0d7fd7e03719 | OpenRouter reasoning capabilities survive cache and filter efforts in tests. Desktop selection and request need end-to-end evidence. |
| ba20ce4e2337 | Explicit thinking choices and defaults remain a runtime policy. Verify reload and subagent behavior against final build. |
| 010930fdb932 | OAuth callback/pasted redirect and stored Codex login tests pass using mocks. Real subscriptions remain unqualified. |
| 7345efd76660 | services/ollama.rs exposes instance management and async calls; management_api_against_mock_server and CRUD persistence pass. Isolated GUI CRUD and actual local model loading remain to verify. |
| 6b086d3479de | generic_openai_compatible_discovery and catalog construction pass; panel hides Ollama-only operations. |
| a6bf5e96e54c | openai.rs discovered_image_model_uses_image_generation_endpoint passes. Desktop playback and persistence require a fresh GUI check. |
| e90c13b870a1 | Historical Plex/R9700 generation and recovery evidence only. No live GPU or Plex call in this audit. |
| 570e6c041196 | image_model_uploads_latest_attachments_as_multipart_edits passes. chat/attachments.rs supports clipboard images, and chat.rs prepares dropped paths. Verify real multimodal request from Bevy before claiming live parity. |
| 7cbfd564abc5 | chat/transcript/media.rs renders images and offers Copy and project-scoped Save. Check original aspect ratio and clipboard/save bytes in live and reopened Bevy sessions. |
| 7f8bf62daf6f | media.rs routes Attach to the originating local conversation; chat.rs consumes the attachment. Verify reopened image with existing draft and attachments on Bevy. |
| 05436ae7a6f5 | qt-core images tests cover sniffing, orientation and resize. GUI preference exposure and platform clipboard behavior need checking. |
| faa0721a3212 | services/llama.rs exposes model selection, load, discovery, Use in chat, playground and runtime controls. Native enum mapping passes; native generation/offload requires a real GGUF/device test. |
| dd33486f9b13 | llama_commands tests cover grammar confinement, tool loop, repeated outputs, policy and errors. Native command integration is opt-in and was not exercised in the workspace log. |

## Loopback chat evidence

Executed the existing compiled test binary
`/home/adam/development/qt-e1-verify-01a2ba47/debug/deps/e2e-77ae6ddb72fa6041 --exact json_mode_prints_pi_event_lines_and_exit_codes --nocapture`.
Result 1 passed. The test sets a temporary agent home, configures
`ollama:mock` at a loopback listener and checks the recorded chat POST's
last user content, streamed response, usage and error handling. This is a
compiled artifact from the workspace log, not a rebuild of the current
working tree. It exercises OpenAI-compatible chat, not Ollama's native
management API or a real Ollama model.

## Desktop qualification still required

The Bevy/egui app retains the local-model and Ollama panels and transcript
media actions in shared host code. Verify on an isolated display with a
local fixture: attach a clipboard image and image path, inspect the request,
copy/save a live and reopened image, attach it with an existing draft,
and check provider capability routing. Verify llama discovery, load,
generation, embeddings, offload settings and Use in chat with a pinned
GGUF and available device. The historical Linux Vulkan/CPU result does not
establish the current desktop build or other platforms. Avoid changing
register completion based on historical screenshots or mocks alone.

## Follow-up on the Bevy desktop

On Linux 779274e1, sdk/check-provider-images.py exercised generation, ordinary
chat and multipart edits against loopback. The generated and reopened 64 × 32
PNG each occupied 360 × 180 pixels. Save retained the original PNG bytes. The
reopened attachment and a second pasted PNG arrived in order with the existing
draft. Literal mixed text and missing paths stayed in the prompt. A local file
URL produced one attachment. Evidence is in target/p5-rc/provider-images-owner9-extended.
This checks the client independently of historical Plex, driver and GPU evidence.

The CPU-only llama_commands_native test passed with the Qwen 3B model,
including grammar control, real tool output and repeat detection. See
target/p5-rc/native-commands.log. The CLI child fixture separately exercises
reasoning policy on synchronous and persistent launches.
